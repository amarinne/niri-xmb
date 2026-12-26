//! XDG app icon resolver.
//!
//! Lookup pipeline for a given `app_id` (Wayland app_id / Niri window class):
//!   1. Scan `{XDG_DATA_DIRS}/applications/*.desktop` → app_id/wmclass → icon name
//!   2. Find a PNG or SVG file in XDG icon themes or pixmaps directories
//!   3. Decode to RGBA bytes and scale to `icon_size × icon_size`
//!   4. Cache result (None = not found — falls through to glyph / letter fallback)
//!
//! Desktop file scanning is deferred to first lookup. After that every hit is
//! cached so subsequent renders cost only a HashMap lookup. A miss is looked up
//! again once an application directory changes, so an app installed while the
//! daemon runs gets its icon.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use tracing::debug;

/// How often a missing icon may check whether an application was installed.
const INSTALL_CHECK_INTERVAL: Duration = Duration::from_secs(2);
/// Upper bound on cached pre-scaled premultiplied icon bitmaps.
const SCALED_ICON_CACHE_CAPACITY: usize = 256;

/// Decoded icon: (width, height, RGBA bytes).
pub type IconData = (u32, u32, Vec<u8>);
/// Pre-scaled premultiplied icon bitmap ready for 1:1 compositing.
pub type ScaledIconData = Arc<[tiny_skia::PremultipliedColorU8]>;

#[derive(Debug, Clone)]
struct DesktopApp {
    icon: String,
    name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SearchDirKind {
    Theme,
    Pixmaps,
}

struct IconDirEntry {
    dir: PathBuf,
    kind: SearchDirKind,
}

#[derive(Debug, Clone)]
struct IndexedIcon {
    rank: u32,
    dir_idx: usize,
    file_name: Box<str>,
}

/// Lazily populated icon directory index preserving exact XDG search order.
///
/// Directories are pruned to those that exist on disk once, then read with
/// `read_dir` on demand only as far down the priority list as needed to
/// resolve a lookup. Each directory is read at most once for the life of the
/// cache.
struct IconIndex {
    dirs: Vec<IconDirEntry>,
    scanned_dirs: usize,
    exact: HashMap<Box<str>, IndexedIcon>,
    lower: HashMap<Box<str>, IndexedIcon>,
}

impl IconIndex {
    fn discover(data_dirs: &[String]) -> Self {
        let home = home_dir();

        let sizes = [
            "128x128",
            "256x256",
            "512x512",
            "1024x1024",
            "192x192",
            "96x96",
            "72x72",
            "64x64",
            "scalable",
            "48x48",
            "36x36",
            "32x32",
            "24x24",
            "22x22",
            "16x16",
            "0x0",
        ];
        let contexts = [
            "apps",
            "devices",
            "actions",
            "places",
            "mimetypes",
            "status",
        ];

        let mut themes = Vec::new();
        if let Some(theme) = gtk_icon_theme(&home) {
            themes.push(theme);
        }
        themes.extend(["hicolor".into(), "Adwaita".into(), "HighContrast".into()]);
        themes.dedup();

        let mut dirs = Vec::new();
        let mut seen_roots = Vec::new();
        for directory in data_dirs {
            let icons_root = PathBuf::from(directory).join("icons");
            if seen_roots.contains(&icons_root) || !icons_root.is_dir() {
                continue;
            }
            seen_roots.push(icons_root.clone());
            for theme in &themes {
                let theme_dir = icons_root.join(theme);
                if !theme_dir.is_dir() {
                    continue;
                }
                for size in sizes {
                    let size_dir = theme_dir.join(size);
                    if !size_dir.is_dir() {
                        continue;
                    }
                    for context in contexts {
                        let ctx_dir = size_dir.join(context);
                        if ctx_dir.is_dir() {
                            dirs.push(IconDirEntry {
                                dir: ctx_dir,
                                kind: SearchDirKind::Theme,
                            });
                        }
                    }
                }
            }
        }

        for directory in data_dirs {
            let pixmaps = PathBuf::from(directory).join("pixmaps");
            if pixmaps.is_dir() {
                dirs.push(IconDirEntry {
                    dir: pixmaps,
                    kind: SearchDirKind::Pixmaps,
                });
            }
        }

        Self {
            dirs,
            scanned_dirs: 0,
            exact: HashMap::new(),
            lower: HashMap::new(),
        }
    }

    fn lookup(&self, icon_name: &str, lower_name: &str) -> Option<PathBuf> {
        let exact_hit = self.exact.get(icon_name);
        let lower_hit = self.lower.get(lower_name);
        let best = match (exact_hit, lower_hit) {
            (Some(a), Some(b)) => Some(if a.rank <= b.rank { a } else { b }),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }?;
        Some(self.dirs[best.dir_idx].dir.join(best.file_name.as_ref()))
    }

    fn find(&mut self, icon_name: &str) -> Option<PathBuf> {
        let direct = Path::new(icon_name);
        if direct.is_absolute() && direct.is_file() {
            return Some(direct.to_path_buf());
        }

        let lower_name = icon_name.to_lowercase();
        if let Some(path) = self.lookup(icon_name, &lower_name) {
            return Some(path);
        }

        while self.scanned_dirs < self.dirs.len() {
            let dir_idx = self.scanned_dirs;
            self.scanned_dirs += 1;
            self.scan_dir(dir_idx);
            if let Some(path) = self.lookup(icon_name, &lower_name) {
                return Some(path);
            }
        }
        None
    }

    fn scan_dir(&mut self, dir_idx: usize) {
        let entry = &self.dirs[dir_idx];
        let kind = entry.kind;
        let Ok(read_dir) = std::fs::read_dir(&entry.dir) else {
            return;
        };
        let base_rank = (dir_idx as u32) * 8;
        for item in read_dir.flatten() {
            let file_name_os = item.file_name();
            let Some(file_name) = file_name_os.to_str() else {
                continue;
            };
            let (stem, ext_rank) = if let Some(stem) = file_name.strip_suffix(".png") {
                (stem, 0u32)
            } else if let Some(stem) = file_name.strip_suffix(".svg") {
                (stem, 1u32)
            } else if kind == SearchDirKind::Pixmaps {
                // Only regular files/symlinks to files match the bare pixmaps fallback.
                if !item.path().is_file() {
                    continue;
                }
                (file_name, 2u32)
            } else {
                continue;
            };

            let exact_rank = base_rank + ext_rank;
            insert_if_better(&mut self.exact, stem, exact_rank, dir_idx, file_name);

            let lower_rank = base_rank + 4 + ext_rank;
            if stem.bytes().all(|b| !b.is_ascii_uppercase()) && stem.is_ascii() {
                insert_if_better(&mut self.lower, stem, lower_rank, dir_idx, file_name);
            } else {
                let stem_lower = stem.to_lowercase();
                insert_if_better(&mut self.lower, &stem_lower, lower_rank, dir_idx, file_name);
            }
        }
    }
}

fn insert_if_better(
    map: &mut HashMap<Box<str>, IndexedIcon>,
    key: &str,
    rank: u32,
    dir_idx: usize,
    file_name: &str,
) {
    if let Some(existing) = map.get_mut(key) {
        if rank < existing.rank {
            existing.rank = rank;
            existing.dir_idx = dir_idx;
            existing.file_name = file_name.into();
        }
    } else {
        map.insert(
            key.into(),
            IndexedIcon {
                rank,
                dir_idx,
                file_name: file_name.into(),
            },
        );
    }
}

pub struct IconCache {
    /// app_id (lowercase) → shared pixel data (None = confirmed not found)
    cache: HashMap<String, Option<Arc<IconData>>>,
    /// icon_name (lowercase) → shared pixel data across apps using the same icon
    file_cache: HashMap<String, Option<Arc<IconData>>>,
    /// `(dst_size -> app_id_lowercase -> (premultiplied pixels, lru_tick))` for 1:1 frame blits.
    scaled_cache: HashMap<u32, HashMap<Box<str>, (ScaledIconData, u64)>>,
    scaled_cache_count: usize,
    scaled_cache_clock: u64,
    /// Keys that map to icon names: wm_class, exec_basename, desktop_name, etc.
    desktop_map: HashMap<String, (Arc<DesktopApp>, u8)>,
    desktop_scanned: bool,
    icon_index: Option<IconIndex>,
    icon_size: u32,
    data_dirs: Vec<String>,
    /// Modification times of the application directories at the last scan.
    applications_seen: Vec<Option<SystemTime>>,
    next_install_check: Option<Instant>,
}

impl Default for IconCache {
    fn default() -> Self {
        Self {
            cache: HashMap::new(),
            file_cache: HashMap::new(),
            scaled_cache: HashMap::new(),
            scaled_cache_count: 0,
            scaled_cache_clock: 0,
            desktop_map: HashMap::new(),
            desktop_scanned: false,
            icon_index: None,
            icon_size: 128,
            data_dirs: xdg_data_dirs(&home_dir()),
            applications_seen: Vec::new(),
            next_install_check: None,
        }
    }
}

impl IconCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Return RGBA bytes for the best available icon for `app_id`, or `None`.
    /// Resolution order:
    ///   1. XDG .desktop + hicolor + pixmaps
    pub fn get(&mut self, app_id: &str) -> Option<&IconData> {
        if app_id.is_ascii() && app_id.bytes().all(|b| !b.is_ascii_uppercase()) {
            let needs_resolve = match self.cache.get(app_id) {
                None => true,
                Some(None) => self.applications_changed(),
                Some(Some(_)) => false,
            };
            if needs_resolve {
                self.resolve(app_id);
            }
            return self.cache.get(app_id).and_then(|v| v.as_deref());
        }

        let key = app_id.to_lowercase();

        if !self.cache.contains_key(&key) {
            self.resolve(&key);
        }
        if self.cache[&key].is_none() && self.applications_changed() {
            self.resolve(&key);
        }
        self.cache.get(&key).and_then(|v| v.as_deref())
    }

    /// Return a cached `size × size` premultiplied bitmap for `app_id`,
    /// resampling once per `(app_id, size)` so steady-state bar and popup
    /// frames perform 1:1 compositing instead of per-frame bilinear filtering.
    pub fn get_scaled_premult(&mut self, app_id: &str, size: u32) -> Option<ScaledIconData> {
        if size == 0 {
            return None;
        }
        self.scaled_cache_clock += 1;
        let clock = self.scaled_cache_clock;
        let ascii_lower = app_id.is_ascii() && app_id.bytes().all(|b| !b.is_ascii_uppercase());
        if ascii_lower
            && let Some(bucket) = self.scaled_cache.get_mut(&size)
            && let Some((hit, used)) = bucket.get_mut(app_id)
        {
            *used = clock;
            return Some(Arc::clone(hit));
        }

        let key_owned;
        let key: &str = if ascii_lower {
            app_id
        } else {
            key_owned = app_id.to_lowercase();
            &key_owned
        };
        if !ascii_lower
            && let Some(bucket) = self.scaled_cache.get_mut(&size)
            && let Some((hit, used)) = bucket.get_mut(key)
        {
            *used = clock;
            return Some(Arc::clone(hit));
        }

        let (width, height, rgba) = self.get(key)?;
        let resampled = crate::draw::resample_icon_premult(
            crate::draw::IconBitmap {
                rgba,
                width: *width,
                height: *height,
            },
            size,
        );
        if resampled.is_empty() {
            return None;
        }
        let shared: ScaledIconData = Arc::from(resampled);
        let bucket = self.scaled_cache.entry(size).or_default();
        if bucket
            .insert(key.into(), (Arc::clone(&shared), clock))
            .is_none()
        {
            self.scaled_cache_count += 1;
        }
        if self.scaled_cache_count > SCALED_ICON_CACHE_CAPACITY {
            let mut stamps: Vec<u64> = self
                .scaled_cache
                .values()
                .flat_map(|b| b.values().map(|(_, used)| *used))
                .collect();
            let keep = SCALED_ICON_CACHE_CAPACITY / 2;
            stamps.sort_unstable();
            let cutoff = stamps[stamps.len() - keep];
            let mut remaining = 0usize;
            self.scaled_cache.retain(|_, b| {
                b.retain(|_, (_, used)| *used >= cutoff);
                remaining += b.len();
                !b.is_empty()
            });
            self.scaled_cache_count = remaining;
        }
        Some(shared)
    }

    fn resolve(&mut self, key: &str) {
        self.ensure_desktop_scanned();
        let icon_name = self.resolve_icon_name(key);
        let data = icon_name.and_then(|name| self.load_icon(&name));
        self.cache.insert(key.to_string(), data);
    }

    /// Forget every miss and the scanned entries when an application was
    /// installed or removed since the last scan.
    fn applications_changed(&mut self) -> bool {
        let now = Instant::now();
        if self.next_install_check.is_some_and(|next| now < next) {
            return false;
        }
        self.next_install_check = Some(now + INSTALL_CHECK_INTERVAL);
        if applications_modified(&self.data_dirs) == self.applications_seen {
            return false;
        }
        self.cache.retain(|_, icon| icon.is_some());
        self.file_cache.retain(|_, icon| icon.is_some());
        self.scaled_cache.clear();
        self.scaled_cache_count = 0;
        self.icon_index = None;
        self.desktop_scanned = false;
        true
    }

    /// Human-readable application name from the matching desktop entry.
    pub fn app_label(&mut self, app_id: &str) -> Option<String> {
        self.app_label_str(app_id).map(str::to_owned)
    }

    /// Borrow the human-readable application name without allocating.
    pub fn app_label_str(&mut self, app_id: &str) -> Option<&str> {
        self.ensure_desktop_scanned();
        self.resolve_desktop_app(app_id)
            .map(|app| app.name.as_str())
    }

    fn ensure_desktop_scanned(&mut self) {
        if self.desktop_scanned {
            return;
        }
        self.applications_seen = applications_modified(&self.data_dirs);
        self.desktop_map = scan_desktop_files(&self.data_dirs);
        self.desktop_scanned = true;
        debug!("icons: scanned {} desktop entries", self.desktop_map.len());
    }

    fn resolve_desktop_app(&self, app_id: &str) -> Option<&DesktopApp> {
        if app_id.bytes().all(|b| !b.is_ascii_uppercase())
            && let Some((app, _)) = self.desktop_map.get(app_id)
        {
            return Some(app.as_ref());
        }
        app_id_candidates(app_id).into_iter().find_map(|candidate| {
            self.desktop_map
                .get(&candidate)
                .map(|(app, _)| app.as_ref())
        })
    }

    fn resolve_icon_name(&self, app_id: &str) -> Option<String> {
        self.resolve_desktop_app(app_id)
            .map(|app| app.icon.clone())
            .or_else(|| Some(app_id.to_string()))
    }

    fn load_icon(&mut self, icon_name: &str) -> Option<Arc<IconData>> {
        let key = icon_name.to_lowercase();

        if let Some(cached) = self.file_cache.get(&key) {
            return cached.clone();
        }

        let data_dirs = &self.data_dirs;
        let index = self
            .icon_index
            .get_or_insert_with(|| IconIndex::discover(data_dirs));
        let result = index
            .find(icon_name)
            .and_then(|path| load_icon_rgba(&path, self.icon_size))
            .map(Arc::new);

        self.file_cache.insert(key, result.clone());
        result
    }
}

fn app_id_candidates(app_id: &str) -> Vec<String> {
    let app_id = app_id.to_lowercase();
    let mut candidates = vec![app_id.clone()];
    let mut push = |candidate: String| {
        if !candidate.is_empty() && !candidates.contains(&candidate) {
            candidates.push(candidate);
        }
    };

    for suffix in ["-terminal", "_terminal", ".terminal", "-window", "_window"] {
        if let Some(base) = app_id.strip_suffix(suffix) {
            push(base.to_string());
        }
    }

    if app_id.contains('.') {
        let parts: Vec<&str> = app_id.split('.').collect();
        if let Some(last) = parts.last() {
            push((*last).to_string());
        }
        if parts.len() >= 2 {
            push(format!(
                "{}-{}",
                parts[parts.len() - 2],
                parts[parts.len() - 1]
            ));
        }
    }

    candidates
}

// ── .desktop file scanning ─────────────────────────────────────────────────────

fn xdg_data_dirs(home: &str) -> Vec<String> {
    let mut dirs = Vec::new();
    let mut push = |dir: String| {
        if !dir.is_empty() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    };

    match std::env::var("XDG_DATA_HOME") {
        Ok(dir) if !dir.is_empty() => push(dir),
        _ => push(format!("{home}/.local/share")),
    }
    push(format!("{home}/.local/share/flatpak/exports/share"));

    if let Ok(value) = std::env::var("XDG_DATA_DIRS") {
        for dir in value.split(':').filter(|dir| !dir.is_empty()) {
            push(dir.into());
        }
    }

    push("/var/lib/flatpak/exports/share".into());
    push("/usr/local/share".into());
    push("/usr/share".into());
    dirs
}

fn application_dirs(data_dirs: &[String]) -> impl Iterator<Item = PathBuf> {
    data_dirs
        .iter()
        .map(|dir| Path::new(dir).join("applications"))
}

fn applications_modified(data_dirs: &[String]) -> Vec<Option<SystemTime>> {
    application_dirs(data_dirs)
        .map(|dir| std::fs::metadata(dir).and_then(|meta| meta.modified()).ok())
        .collect()
}

fn scan_desktop_files(data_dirs: &[String]) -> HashMap<String, (Arc<DesktopApp>, u8)> {
    let mut map: HashMap<String, (Arc<DesktopApp>, u8)> = HashMap::new();
    let mut read_buf = String::with_capacity(4096);

    for dir in application_dirs(data_dirs) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                continue;
            }
            parse_desktop_file_with_buf(&path, &mut read_buf, &mut map);
        }
    }

    map
}

#[cfg(test)]
fn parse_desktop_file(path: &Path, map: &mut HashMap<String, (Arc<DesktopApp>, u8)>) {
    let mut buf = String::new();
    parse_desktop_file_with_buf(path, &mut buf, map);
}

fn parse_desktop_file_with_buf(
    path: &Path,
    content: &mut String,
    map: &mut HashMap<String, (Arc<DesktopApp>, u8)>,
) {
    use std::io::Read;
    content.clear();
    let Ok(mut file) = std::fs::File::open(path) else {
        return;
    };
    if file.read_to_string(content).is_err() {
        return;
    }

    let mut in_entry = false;
    let mut saw_entry = false;
    let mut icon_name: Option<String> = None;
    let mut display_name: Option<String> = None;
    let mut keys: Vec<(String, u8)> = Vec::new();

    for line in content.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            if line == "[Desktop Entry]" {
                in_entry = true;
                saw_entry = true;
            } else if saw_entry {
                break;
            } else {
                in_entry = false;
            }
            continue;
        }
        if !in_entry {
            continue;
        }

        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let (k, v) = (k.trim(), v.trim());

        match k {
            "Icon" => {
                icon_name = Some(v.to_string());
            }
            "Name" => {
                display_name = Some(v.to_string());
                keys.push((v.to_lowercase(), 10));
            }
            "StartupWMClass" => {
                keys.push((v.to_lowercase(), 90));
            }
            "Exec" => {
                // Strip path and flags to get the bare executable name
                if let Some(exe) = v.split_whitespace().next() {
                    let base = exe.rsplit('/').next().unwrap_or(exe);
                    // Strip common wrappers (env, flatpak run, etc.)
                    let base = base.trim_end_matches(".sh");
                    // Prefer the main launcher over helper entries that reuse
                    // its executable with a fixed mode such as
                    // `gnome-disks --restore-disk-image %U`.
                    let fixed_args = v
                        .split_whitespace()
                        .skip(1)
                        .filter(|arg| !arg.starts_with('%'))
                        .count();
                    let score = 60u8.saturating_sub(fixed_args.min(20) as u8);
                    keys.push((base.to_lowercase(), score));
                }
            }
            _ => {}
        }
    }

    // Also register the .desktop filename stem (e.g. "org.gnome.Files" → "org.gnome.files")
    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
        keys.push((stem.to_lowercase(), 100));
        // And short form
        if stem.contains('.')
            && let Some(last) = stem.rsplit('.').next()
        {
            keys.push((last.to_lowercase(), 80));
        }
    }

    if let Some(icon) = icon_name {
        let name = display_name.unwrap_or_else(|| icon.clone());
        let app = Arc::new(DesktopApp { icon, name });
        for (key, match_score) in keys {
            if !key.is_empty() {
                match map.entry(key) {
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        entry.insert((Arc::clone(&app), match_score));
                    }
                    std::collections::hash_map::Entry::Occupied(mut entry)
                        if match_score > entry.get().1 =>
                    {
                        entry.insert((Arc::clone(&app), match_score));
                    }
                    std::collections::hash_map::Entry::Occupied(_) => {}
                }
            }
        }
    }
}

// ── icon file lookup ──────────────────────────────────────────────────────────

#[cfg(test)]
fn find_icon_file_in_roots(
    icon_name: &str,
    roots: &[String],
    themes: &[String],
    sizes: &[&str],
) -> Option<PathBuf> {
    let mut names = vec![icon_name.to_string()];
    let lowercase = icon_name.to_lowercase();
    if lowercase != icon_name {
        names.push(lowercase);
    }
    let contexts = [
        "apps",
        "devices",
        "actions",
        "places",
        "mimetypes",
        "status",
    ];

    for root in roots {
        for theme in themes {
            for size in sizes {
                for context in contexts {
                    for name in &names {
                        for extension in ["png", "svg"] {
                            let path = PathBuf::from(root)
                                .join(theme)
                                .join(size)
                                .join(context)
                                .join(format!("{name}.{extension}"));
                            if path.is_file() {
                                return Some(path);
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

/// Read the GTK icon theme name from the user's GTK settings file.
fn gtk_icon_theme(home: &str) -> Option<String> {
    let candidates = [
        format!("{home}/.config/gtk-3.0/settings.ini"),
        format!("{home}/.config/gtk-4.0/settings.ini"),
    ];
    for path in &candidates {
        let Ok(content) = std::fs::read_to_string(path) else {
            continue;
        };
        for line in content.lines() {
            if let Some(rest) = line.strip_prefix("gtk-icon-theme-name")
                && let Some(v) = rest.split('=').nth(1)
            {
                let name = v.trim().trim_matches('"').trim().to_string();
                if !name.is_empty() {
                    return Some(name);
                }
            }
        }
    }
    None
}

fn home_dir() -> String {
    std::env::var("HOME").unwrap_or_else(|_| "/root".into())
}

// ── image loading ─────────────────────────────────────────────────────────────

fn load_icon_rgba(path: &Path, icon_size: u32) -> Option<IconData> {
    match path.extension().and_then(|extension| extension.to_str()) {
        Some(extension) if extension.eq_ignore_ascii_case("png") => load_png_rgba(path, icon_size),
        Some(extension) if extension.eq_ignore_ascii_case("svg") => load_svg_rgba(path, icon_size),
        _ => None,
    }
}

fn load_svg_rgba(path: &Path, icon_size: u32) -> Option<IconData> {
    let geometry = format!("{icon_size}x{icon_size}");
    let output = Command::new("magick")
        .args(["-background", "none"])
        .arg(path)
        .args([
            "-resize", &geometry, "-gravity", "center", "-extent", &geometry, "-depth", "8",
            "rgba:-",
        ])
        .output()
        .ok()?;
    let expected = icon_size as usize * icon_size as usize * 4;
    if !output.status.success() || output.stdout.len() != expected {
        return None;
    }
    Some((icon_size, icon_size, output.stdout))
}

fn load_png_rgba(path: &Path, max_dim: u32) -> Option<(u32, u32, Vec<u8>)> {
    let file = std::fs::File::open(path).ok()?;
    let (w, h, rgba) = decode_png_rgba(std::io::BufReader::new(file))?;
    if max_dim > 0 && (w > max_dim || h > max_dim) {
        Some(downscale_rgba_box(&rgba, w, h, max_dim))
    } else {
        Some((w, h, rgba))
    }
}

/// Premultiplied area-average downscale so oversized 512px/1024px PNG icons
/// stay bounded to `max_dim` in memory and render without aliasing.
fn downscale_rgba_box(src: &[u8], src_w: u32, src_h: u32, max_dim: u32) -> IconData {
    let (dst_w, dst_h) = if src_w >= src_h {
        let w = max_dim;
        let h = ((u64::from(src_h) * u64::from(max_dim) + u64::from(src_w) / 2) / u64::from(src_w))
            .max(1) as u32;
        (w, h)
    } else {
        let h = max_dim;
        let w = ((u64::from(src_w) * u64::from(max_dim) + u64::from(src_h) / 2) / u64::from(src_h))
            .max(1) as u32;
        (w, h)
    };

    let mut out = vec![0u8; (dst_w as usize) * (dst_h as usize) * 4];
    let sw = src_w as usize;
    let sh = src_h as usize;
    let dw = dst_w as usize;
    let dh = dst_h as usize;

    // Specialized exact 2×2 (256->128) and 4×4 (512->128) box downscale fast paths.
    if sw == dw * 2 && sh == dh * 2 {
        let (src_px, _) = src.as_chunks::<4>();
        let (dst_px, _) = out.as_chunks_mut::<4>();
        for dy in 0..dh {
            let r0 = &src_px[(dy * 2) * sw..(dy * 2 + 1) * sw];
            let r1 = &src_px[(dy * 2 + 1) * sw..(dy * 2 + 2) * sw];
            let dst_row = &mut dst_px[dy * dw..(dy + 1) * dw];
            for (dx, dst) in dst_row.iter_mut().enumerate() {
                let sx = dx * 2;
                let p0 = r0[sx];
                let p1 = r0[sx + 1];
                let p2 = r1[sx];
                let p3 = r1[sx + 1];
                let a0 = u32::from(p0[3]);
                let a1 = u32::from(p1[3]);
                let a2 = u32::from(p2[3]);
                let a3 = u32::from(p3[3]);
                let sum_a = a0 + a1 + a2 + a3;
                if sum_a == 0 {
                    continue;
                }
                if sum_a == 1020 {
                    *dst = [
                        ((u32::from(p0[0])
                            + u32::from(p1[0])
                            + u32::from(p2[0])
                            + u32::from(p3[0])
                            + 2)
                            >> 2) as u8,
                        ((u32::from(p0[1])
                            + u32::from(p1[1])
                            + u32::from(p2[1])
                            + u32::from(p3[1])
                            + 2)
                            >> 2) as u8,
                        ((u32::from(p0[2])
                            + u32::from(p1[2])
                            + u32::from(p2[2])
                            + u32::from(p3[2])
                            + 2)
                            >> 2) as u8,
                        255,
                    ];
                } else {
                    let sum_r = u32::from(p0[0]) * a0
                        + u32::from(p1[0]) * a1
                        + u32::from(p2[0]) * a2
                        + u32::from(p3[0]) * a3;
                    let sum_g = u32::from(p0[1]) * a0
                        + u32::from(p1[1]) * a1
                        + u32::from(p2[1]) * a2
                        + u32::from(p3[1]) * a3;
                    let sum_b = u32::from(p0[2]) * a0
                        + u32::from(p1[2]) * a1
                        + u32::from(p2[2]) * a2
                        + u32::from(p3[2]) * a3;
                    *dst = [
                        ((sum_r + sum_a / 2) / sum_a).min(255) as u8,
                        ((sum_g + sum_a / 2) / sum_a).min(255) as u8,
                        ((sum_b + sum_a / 2) / sum_a).min(255) as u8,
                        ((sum_a + 2) >> 2).min(255) as u8,
                    ];
                }
            }
        }
        return (dst_w, dst_h, out);
    }

    if sw == dw * 4 && sh == dh * 4 {
        let (src_px, _) = src.as_chunks::<4>();
        let (dst_px, _) = out.as_chunks_mut::<4>();
        for dy in 0..dh {
            let y0 = dy * 4;
            let dst_row = &mut dst_px[dy * dw..(dy + 1) * dw];
            for (dx, dst) in dst_row.iter_mut().enumerate() {
                let x0 = dx * 4;
                let mut sum_r = 0u32;
                let mut sum_g = 0u32;
                let mut sum_b = 0u32;
                let mut sum_a = 0u32;
                for sy in y0..y0 + 4 {
                    let row = &src_px[sy * sw + x0..sy * sw + x0 + 4];
                    for &p in row {
                        let a = u32::from(p[3]);
                        if a == 0 {
                            continue;
                        }
                        sum_a += a;
                        sum_r += u32::from(p[0]) * a;
                        sum_g += u32::from(p[1]) * a;
                        sum_b += u32::from(p[2]) * a;
                    }
                }
                if sum_a == 0 {
                    continue;
                }
                *dst = [
                    ((sum_r + sum_a / 2) / sum_a).min(255) as u8,
                    ((sum_g + sum_a / 2) / sum_a).min(255) as u8,
                    ((sum_b + sum_a / 2) / sum_a).min(255) as u8,
                    ((sum_a + 8) >> 4).min(255) as u8,
                ];
            }
        }
        return (dst_w, dst_h, out);
    }

    // Fast path for exact integer ratios (256->128, 512->128, 1024->128).
    let max_block = (sw.div_ceil(dw)).saturating_mul(sh.div_ceil(dh));
    let use_u32 = max_block <= 65_536;

    for dy in 0..dh {
        let y0 = dy * sh / dh;
        let y1 = ((dy + 1) * sh / dh).max(y0 + 1).min(sh);
        let dst_row = dy * dw;
        for dx in 0..dw {
            let x0 = dx * sw / dw;
            let x1 = ((dx + 1) * sw / dw).max(x0 + 1).min(sw);
            let dst_off = (dst_row + dx) * 4;
            if use_u32 {
                let mut sum_r = 0u32;
                let mut sum_g = 0u32;
                let mut sum_b = 0u32;
                let mut sum_a = 0u32;
                let count = ((y1 - y0) * (x1 - x0)) as u32;
                for sy in y0..y1 {
                    let row = sy * sw;
                    for sx in x0..x1 {
                        let off = (row + sx) * 4;
                        let a = u32::from(src[off + 3]);
                        if a == 0 {
                            continue;
                        }
                        sum_a += a;
                        sum_r += u32::from(src[off]) * a;
                        sum_g += u32::from(src[off + 1]) * a;
                        sum_b += u32::from(src[off + 2]) * a;
                    }
                }
                if sum_a == 0 {
                    continue;
                }
                out[dst_off] = ((sum_r + sum_a / 2) / sum_a).min(255) as u8;
                out[dst_off + 1] = ((sum_g + sum_a / 2) / sum_a).min(255) as u8;
                out[dst_off + 2] = ((sum_b + sum_a / 2) / sum_a).min(255) as u8;
                out[dst_off + 3] = ((sum_a + count / 2) / count).min(255) as u8;
            } else {
                let mut sum_r = 0u64;
                let mut sum_g = 0u64;
                let mut sum_b = 0u64;
                let mut sum_a = 0u64;
                let count = ((y1 - y0) * (x1 - x0)) as u64;
                for sy in y0..y1 {
                    let row = sy * sw;
                    for sx in x0..x1 {
                        let off = (row + sx) * 4;
                        let a = u64::from(src[off + 3]);
                        if a == 0 {
                            continue;
                        }
                        sum_a += a;
                        sum_r += u64::from(src[off]) * a;
                        sum_g += u64::from(src[off + 1]) * a;
                        sum_b += u64::from(src[off + 2]) * a;
                    }
                }
                if sum_a == 0 {
                    continue;
                }
                out[dst_off] = ((sum_r + sum_a / 2) / sum_a).min(255) as u8;
                out[dst_off + 1] = ((sum_g + sum_a / 2) / sum_a).min(255) as u8;
                out[dst_off + 2] = ((sum_b + sum_a / 2) / sum_a).min(255) as u8;
                out[dst_off + 3] = ((sum_a + count / 2) / count).min(255) as u8;
            }
        }
    }

    (dst_w, dst_h, out)
}

fn decode_png_rgba(reader: impl std::io::Read) -> Option<(u32, u32, Vec<u8>)> {
    let mut decoder = png::Decoder::new(reader);
    // Expand palette-indexed, sub-byte grayscale (1/2/4-bit), and tRNS chunks
    // into 8-bit samples, and strip 16-bit channels down to 8-bit.
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let buf_size = reader.output_buffer_size();
    let mut buf = vec![0u8; buf_size];
    let info = reader.next_frame(&mut buf).ok()?;

    if info.bit_depth != png::BitDepth::Eight || info.width == 0 || info.height == 0 {
        return None;
    }

    let w = info.width;
    let h = info.height;
    let pixels = usize::try_from(w)
        .ok()?
        .checked_mul(usize::try_from(h).ok()?)?;
    let frame = buf.get(..info.buffer_size())?;

    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => {
            let required = pixels.checked_mul(4)?;
            if frame.len() < required {
                return None;
            }
            buf.truncate(required);
            buf
        }
        png::ColorType::Rgb => {
            let required = pixels.checked_mul(3)?;
            let src = frame.get(..required)?;
            let mut out = Vec::with_capacity(pixels.checked_mul(4)?);
            for chunk in src.as_chunks::<3>().0 {
                out.push(chunk[0]);
                out.push(chunk[1]);
                out.push(chunk[2]);
                out.push(255);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let required = pixels.checked_mul(2)?;
            let src = frame.get(..required)?;
            let mut out = Vec::with_capacity(pixels.checked_mul(4)?);
            for chunk in src.as_chunks::<2>().0 {
                let v = chunk[0];
                out.push(v);
                out.push(v);
                out.push(v);
                out.push(chunk[1]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let src = frame.get(..pixels)?;
            let mut out = Vec::with_capacity(pixels.checked_mul(4)?);
            for &v in src {
                out.push(v);
                out.push(v);
                out.push(v);
                out.push(255);
            }
            out
        }
        _ => return None,
    };

    Some((w, h, rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_class_resolves_desktop_icon_and_label() {
        let mut cache = IconCache {
            desktop_scanned: true,
            ..IconCache::default()
        };
        cache.desktop_map.insert(
            "btop".into(),
            (
                Arc::new(DesktopApp {
                    icon: "btop".into(),
                    name: "btop++".into(),
                }),
                100,
            ),
        );

        assert_eq!(
            cache.resolve_icon_name("btop-terminal").as_deref(),
            Some("btop")
        );
        assert_eq!(cache.app_label("btop-terminal").as_deref(), Some("btop++"));
    }

    #[test]
    fn data_dirs_include_flatpak_exports_and_system_fallbacks() {
        let dirs = xdg_data_dirs("/home/test");

        assert!(dirs.contains(&"/home/test/.local/share/flatpak/exports/share".into()));
        assert!(dirs.contains(&"/var/lib/flatpak/exports/share".into()));
        assert!(dirs.contains(&"/usr/local/share".into()));
        assert!(dirs.contains(&"/usr/share".into()));
    }

    #[test]
    fn launcher_with_no_fixed_arguments_wins_exec_alias_collision() {
        let dir = std::env::temp_dir().join(format!("niri-xmb-icons-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let helper = dir.join("helper.desktop");
        let launcher = dir.join("launcher.desktop");
        std::fs::write(
            &helper,
            "[Desktop Entry]\nName=Disk Image Writer\nExec=gnome-disks --restore-disk-image %U\nIcon=drive-removable-media\n",
        )
        .unwrap();
        std::fs::write(
            &launcher,
            "[Desktop Entry]\nName=Disks\nExec=gnome-disks %U\nIcon=org.gnome.DiskUtility\n",
        )
        .unwrap();

        let mut map = HashMap::new();
        parse_desktop_file(&helper, &mut map);
        parse_desktop_file(&launcher, &mut map);

        assert_eq!(map["gnome-disks"].0.icon, "org.gnome.DiskUtility");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn icon_lookup_accepts_large_sizes_and_non_app_contexts() {
        let root = std::env::temp_dir().join(format!("niri-xmb-theme-{}", std::process::id()));
        let large = root.join("hicolor/1024x1024/apps/openlogi.png");
        let device = root.join("Adwaita/scalable/devices/drive-removable-media.svg");
        std::fs::create_dir_all(large.parent().unwrap()).unwrap();
        std::fs::create_dir_all(device.parent().unwrap()).unwrap();
        std::fs::write(&large, b"icon").unwrap();
        std::fs::write(&device, b"icon").unwrap();
        let roots = vec![root.to_string_lossy().into_owned()];
        let themes = vec!["hicolor".into(), "Adwaita".into()];
        let sizes = ["128x128", "1024x1024", "scalable"];

        assert_eq!(
            find_icon_file_in_roots("openlogi", &roots, &themes, &sizes),
            Some(large)
        );
        assert_eq!(
            find_icon_file_in_roots("drive-removable-media", &roots, &themes, &sizes),
            Some(device)
        );
        let _ = std::fs::remove_dir_all(root);
    }

    fn encode_png(
        width: u32,
        height: u32,
        color: png::ColorType,
        depth: png::BitDepth,
        palette: Option<&[u8]>,
        trns: Option<&[u8]>,
        data: &[u8],
    ) -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(color);
        encoder.set_depth(depth);
        if let Some(palette) = palette {
            encoder.set_palette(palette.to_vec());
        }
        if let Some(trns) = trns {
            encoder.set_trns(trns.to_vec());
        }
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(data).unwrap();
        drop(writer);
        out
    }

    #[test]
    fn png_decode_normalizes_packed_grayscale_16bit_and_indexed_palettes() {
        // 1-bit grayscale (4x1 packed into 1 byte: 1, 0, 1, 0 -> 255, 0, 255, 0)
        let gray1 = encode_png(
            4,
            1,
            png::ColorType::Grayscale,
            png::BitDepth::One,
            None,
            None,
            &[0b1010_0000],
        );
        let (w, h, rgba) = decode_png_rgba(gray1.as_slice()).expect("1-bit grayscale decodes");
        assert_eq!((w, h), (4, 1));
        assert_eq!(
            rgba,
            vec![
                255, 255, 255, 255, 0, 0, 0, 255, 255, 255, 255, 255, 0, 0, 0, 255,
            ]
        );

        // 2-bit grayscale (4x1 packed into 1 byte: 0, 1, 2, 3 -> 0, 85, 170, 255)
        let gray2 = encode_png(
            4,
            1,
            png::ColorType::Grayscale,
            png::BitDepth::Two,
            None,
            None,
            &[0b00_01_10_11],
        );
        let (w, h, rgba) = decode_png_rgba(gray2.as_slice()).expect("2-bit grayscale decodes");
        assert_eq!((w, h), (4, 1));
        assert_eq!(
            rgba,
            vec![
                0, 0, 0, 255, 85, 85, 85, 255, 170, 170, 170, 255, 255, 255, 255, 255,
            ]
        );

        // 4-bit grayscale (2x1 packed into 1 byte: 0x0, 0xF -> 0, 255)
        let gray4 = encode_png(
            2,
            1,
            png::ColorType::Grayscale,
            png::BitDepth::Four,
            None,
            None,
            &[0x0F],
        );
        let (w, h, rgba) = decode_png_rgba(gray4.as_slice()).expect("4-bit grayscale decodes");
        assert_eq!((w, h), (2, 1));
        assert_eq!(rgba, vec![0, 0, 0, 255, 255, 255, 255, 255]);

        // 16-bit RGBA (big-endian high/low bytes per channel: R=0x1234, G=0x5678, B=0x9ABC, A=0xDEF0)
        let rgba16 = encode_png(
            1,
            1,
            png::ColorType::Rgba,
            png::BitDepth::Sixteen,
            None,
            None,
            &[0x12, 0x34, 0x56, 0x78, 0x9A, 0xBC, 0xDE, 0xF0],
        );
        let (w, h, rgba) = decode_png_rgba(rgba16.as_slice()).expect("16-bit RGBA decodes");
        assert_eq!((w, h), (1, 1));
        assert_eq!(rgba, vec![0x12, 0x56, 0x9A, 0xDE]);

        // Indexed palette with tRNS alpha
        let palette = [10, 20, 30, 200, 150, 100];
        let trns = [128, 255];
        let indexed = encode_png(
            2,
            1,
            png::ColorType::Indexed,
            png::BitDepth::Eight,
            Some(&palette),
            Some(&trns),
            &[0, 1],
        );
        let (w, h, rgba) = decode_png_rgba(indexed.as_slice()).expect("indexed PNG decodes");
        assert_eq!((w, h), (2, 1));
        assert_eq!(rgba, vec![10, 20, 30, 128, 200, 150, 100, 255]);

        // Corrupt bytes fail cleanly without panicking.
        assert!(decode_png_rgba(b"not a png".as_slice()).is_none());
    }

    #[test]
    fn oversized_png_downscales_to_icon_size_and_preserves_opaque_color() {
        let src = [200u8, 100, 50, 255].repeat(256 * 256);
        let (w, h, dst) = downscale_rgba_box(&src, 256, 256, 128);
        assert_eq!((w, h), (128, 128));
        assert_eq!(dst.len(), 128 * 128 * 4);
        assert_eq!(&dst[..4], &[200, 100, 50, 255]);
    }

    #[test]
    fn lazy_icon_index_preserves_directory_case_and_extension_precedence() {
        let root = std::env::temp_dir().join(format!("niri-xmb-icon-idx-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir0 = root.join("d0");
        let dir1 = root.join("d1");
        let pix = root.join("pix");
        std::fs::create_dir_all(&dir0).unwrap();
        std::fs::create_dir_all(&dir1).unwrap();
        std::fs::create_dir_all(&pix).unwrap();

        // Same dir: .png beats .svg.
        let p_png = dir0.join("app.png");
        let p_svg = dir0.join("app.svg");
        std::fs::write(&p_png, b"png").unwrap();
        std::fs::write(&p_svg, b"svg").unwrap();

        // Earlier dir lowercase beats later dir exact case.
        let earlier_lower = dir0.join("mytool.png");
        let later_exact = dir1.join("MyTool.png");
        std::fs::write(&earlier_lower, b"early").unwrap();
        std::fs::write(&later_exact, b"late").unwrap();

        // Pixmaps bare file fallback.
        let bare = pix.join("bareicon");
        std::fs::write(&bare, b"bare").unwrap();

        let mut index = IconIndex {
            dirs: vec![
                IconDirEntry {
                    dir: dir0,
                    kind: SearchDirKind::Theme,
                },
                IconDirEntry {
                    dir: dir1,
                    kind: SearchDirKind::Theme,
                },
                IconDirEntry {
                    dir: pix,
                    kind: SearchDirKind::Pixmaps,
                },
            ],
            scanned_dirs: 0,
            exact: HashMap::new(),
            lower: HashMap::new(),
        };

        assert_eq!(index.find("app"), Some(p_png));
        assert_eq!(index.scanned_dirs, 1, "early hit stops scanning lower dirs");
        assert_eq!(index.find("MyTool"), Some(earlier_lower));
        assert_eq!(index.find("bareicon"), Some(bare));
        assert_eq!(index.find("missing"), None);

        let _ = std::fs::remove_dir_all(&root);
    }

    /// Installing an app while the daemon runs must not leave its first window
    /// on the letter fallback until a restart.
    #[test]
    fn an_app_installed_after_a_miss_gets_its_icon() {
        let root = std::env::temp_dir().join(format!("niri-xmb-install-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let applications = root.join("applications");
        let icons = root.join("icons/hicolor/48x48/apps");
        std::fs::create_dir_all(&applications).unwrap();
        std::fs::create_dir_all(&icons).unwrap();
        let mut cache = IconCache {
            data_dirs: vec![root.display().to_string()],
            ..IconCache::default()
        };
        assert!(cache.get("org.example.New").is_none());

        std::fs::write(
            applications.join("org.example.New.desktop"),
            "[Desktop Entry]\nName=New\nExec=new\nIcon=new-app\n",
        )
        .unwrap();
        let mut icon = tiny_skia::Pixmap::new(48, 48).unwrap();
        icon.fill(tiny_skia::Color::WHITE);
        icon.save_png(icons.join("new-app.png")).unwrap();
        // Directory times can share one clock tick with the first scan.
        cache.applications_seen = vec![None];

        assert!(
            cache.get("org.example.New").is_none(),
            "checks are spaced out while the icon keeps being drawn"
        );
        cache.next_install_check = None;
        assert!(cache.get("org.example.New").is_some());
        assert_eq!(cache.app_label("org.example.New").as_deref(), Some("New"));
        std::fs::remove_dir_all(root).unwrap();
    }
}
