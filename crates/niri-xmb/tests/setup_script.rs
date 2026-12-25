//! End-to-end checks of `setup.sh` against a local release archive.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Sandbox(PathBuf);

impl Sandbox {
    fn new(name: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("niri-xmb-setup-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("release")).unwrap();
        Self(root)
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.0.join(relative)
    }

    /// Build a release whose binaries and plugin all say `version`.
    fn publish(&self, version: &str) {
        let package = self.path(&format!("package-{version}"));
        let write = |relative: &str, mode: u32| {
            let path = package.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, format!("#!/bin/sh\n# {version}\n")).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        };
        write("niri-xmb", 0o755);
        write("bin/niri-xmb-config-studio", 0o755);
        write("niri-xmb.service", 0o644);
        write("config/niri-xmb.toml.example", 0o644);
        write("share/applications/niri-xmb-config-studio.desktop", 0o644);
        write(
            "share/icons/hicolor/scalable/apps/niri-xmb-config-studio.svg",
            0o644,
        );
        write(
            "share/niri-xmb/noctalia-v5/plugins/niri-xmb/bar.luau",
            0o644,
        );
        let archive = format!("niri-xmb-linux-{}.tar.gz", std::env::consts::ARCH);
        run(Command::new("tar")
            .arg("-czf")
            .arg(self.path("release").join(&archive))
            .arg("-C")
            .arg(&package)
            .arg("."));
        let sums = Command::new("sha256sum")
            .arg(&archive)
            .current_dir(self.path("release"))
            .output()
            .unwrap();
        fs::write(self.path("release/SHA256SUMS"), sums.stdout).unwrap();
    }

    fn setup(&self, args: &[&str]) {
        run(Command::new("sh")
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../setup.sh"))
            .args(args)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", self.path("home"))
            .env(
                "NIRI_XMB_RELEASE_URL",
                format!("file://{}", self.path("release").display()),
            ));
    }

    fn installed(&self, relative: &str) -> Option<String> {
        fs::read_to_string(self.path("home/.local").join(relative)).ok()
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(command: &mut Command) {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{command:?}\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

const PLUGIN: &str = "share/niri-xmb/noctalia-v5/plugins/niri-xmb/bar.luau";
const STUDIO: &str = "bin/niri-xmb-config-studio";
/// What `niri-xmb update` passes, apart from the version and directory.
const UPDATE: [&str; 3] = ["update", "--no-niri-config", "--no-service"];

#[test]
fn an_update_refreshes_an_installed_plugin_and_keeps_studio_opted_out() {
    let sandbox = Sandbox::new("addons");
    sandbox.publish("one");
    sandbox.setup(&["install", "--noctalia", "--no-studio", "--autostart=none"]);
    assert!(sandbox.installed(PLUGIN).unwrap().contains("one"));
    assert!(sandbox.installed(STUDIO).is_none());

    sandbox.publish("two");
    sandbox.setup(&UPDATE);
    assert!(sandbox.installed("bin/niri-xmb").unwrap().contains("two"));
    assert!(
        sandbox.installed(PLUGIN).unwrap().contains("two"),
        "the plugin must match the daemon"
    );
    assert!(
        sandbox.installed(STUDIO).is_none(),
        "--no-studio was undone"
    );
}

#[test]
fn an_update_adds_nothing_and_still_updates_studio() {
    let sandbox = Sandbox::new("plain");
    sandbox.publish("one");
    sandbox.setup(&["install", "--autostart=none"]);
    sandbox.publish("two");
    sandbox.setup(&UPDATE);
    assert!(sandbox.installed(STUDIO).unwrap().contains("two"));
    assert!(sandbox.installed(PLUGIN).is_none());
    assert!(!sandbox.path("home/.config/niri-xmb/config.toml").exists());
}
