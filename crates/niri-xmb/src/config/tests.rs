use super::limits::{MAX_LOGICAL_DIMENSION, MAX_OFFSET};
use super::validate::{validate_length, validate_range};
use super::*;
use crate::draw::StyleColor;
use anyhow::Result;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[test]
fn length_kinds_accept_and_reject_their_boundaries() {
    let cases = [
        (ConfigLengthKind::Dimension, ConfigLength::pixels(1.0), true),
        (
            ConfigLengthKind::Dimension,
            ConfigLength::pixels(0.9),
            false,
        ),
        (
            ConfigLengthKind::Dimension,
            ConfigLength::pixels(MAX_LOGICAL_DIMENSION),
            true,
        ),
        (
            ConfigLengthKind::Dimension,
            ConfigLength::pixels(MAX_LOGICAL_DIMENSION + 0.5),
            false,
        ),
        (
            ConfigLengthKind::Dimension,
            ConfigLength::Percent(0.1),
            true,
        ),
        (
            ConfigLengthKind::Dimension,
            ConfigLength::Percent(0.09),
            false,
        ),
        (
            ConfigLengthKind::Dimension,
            ConfigLength::Percent(100.0),
            true,
        ),
        (
            ConfigLengthKind::Dimension,
            ConfigLength::Percent(100.1),
            false,
        ),
        (
            ConfigLengthKind::Dimension,
            ConfigLength::Percent(f32::NAN),
            false,
        ),
        (
            ConfigLengthKind::Offset,
            ConfigLength::pixels(-MAX_OFFSET),
            true,
        ),
        (
            ConfigLengthKind::Offset,
            ConfigLength::pixels(-MAX_OFFSET - 0.5),
            false,
        ),
        (
            ConfigLengthKind::Offset,
            ConfigLength::pixels(MAX_OFFSET),
            true,
        ),
        (
            ConfigLengthKind::Offset,
            ConfigLength::pixels(MAX_OFFSET + 0.5),
            false,
        ),
        (
            ConfigLengthKind::Offset,
            ConfigLength::Percent(-100.0),
            true,
        ),
        (
            ConfigLengthKind::Offset,
            ConfigLength::Percent(-100.1),
            false,
        ),
        (ConfigLengthKind::Offset, ConfigLength::Percent(100.0), true),
        (
            ConfigLengthKind::Offset,
            ConfigLength::Percent(100.1),
            false,
        ),
        (ConfigLengthKind::Margin, ConfigLength::pixels(0.0), true),
        (ConfigLengthKind::Margin, ConfigLength::pixels(-0.5), false),
        (
            ConfigLengthKind::Margin,
            ConfigLength::pixels(MAX_OFFSET),
            true,
        ),
        (
            ConfigLengthKind::Margin,
            ConfigLength::pixels(MAX_OFFSET + 0.5),
            false,
        ),
        (ConfigLengthKind::Margin, ConfigLength::Percent(0.0), true),
        (ConfigLengthKind::Margin, ConfigLength::Percent(-0.1), false),
        (ConfigLengthKind::Margin, ConfigLength::Percent(100.0), true),
        (
            ConfigLengthKind::Margin,
            ConfigLength::Percent(100.1),
            false,
        ),
    ];
    for (kind, value, accepted) in cases {
        assert_eq!(
            validate_length("field", value, kind.bounds()).is_ok(),
            accepted,
            "{kind:?} should {} {value:?}",
            if accepted { "accept" } else { "reject" }
        );
    }
}

#[test]
fn bar_margin_accepts_only_its_daemon_range() {
    for (margin, accepted) in [(-1, false), (0, true), (8192, true), (8193, false)] {
        let config = Config {
            bars: vec![BarConfig {
                output: "eDP-1".to_string(),
                margin,
                ..BarConfig::default()
            }],
            ..Config::default()
        };
        assert_eq!(config.validate().is_ok(), accepted, "margin {margin}");
    }
}

#[test]
fn range_validation_pins_integer_and_float_boundaries() {
    for (value, accepted) in [(0_u32, true), (10, true), (11, false)] {
        assert_eq!(
            validate_range("field", value, 0, 10).is_ok(),
            accepted,
            "u32 {value}"
        );
    }
    for (value, accepted) in [(0_u64, true), (10, true), (11, false)] {
        assert_eq!(
            validate_range("field", value, 0, 10).is_ok(),
            accepted,
            "u64 {value}"
        );
    }
    for (value, accepted) in [(-1_i32, false), (0, true), (10, true), (11, false)] {
        assert_eq!(
            validate_range("field", value, 0, 10).is_ok(),
            accepted,
            "i32 {value}"
        );
    }
    for value in [0.0_f32, 10.0] {
        assert!(validate_range("field", value, 0.0, 10.0).is_ok());
    }
    for value in [-0.1_f32, 10.1, f32::NAN, f32::INFINITY] {
        assert!(validate_range("field", value, 0.0, 10.0).is_err());
    }
    for value in [0.0_f64, 10.0] {
        assert!(validate_range("field", value, 0.0, 10.0).is_ok());
    }
    for value in [-0.1_f64, 10.1, f64::NAN, f64::INFINITY] {
        assert!(validate_range("field", value, 0.0, 10.0).is_err());
    }

    assert_eq!(
        validate_range("field", 11_u32, 0, 10)
            .unwrap_err()
            .to_string(),
        "field must be between 0 and 10; got 11"
    );
    assert_eq!(
        validate_range("field", f32::NAN, 0.0, 10.0)
            .unwrap_err()
            .to_string(),
        "field must be finite and between 0 and 10; got NaN"
    );
}

/// Format a TOML number without float width or precision noise, so a
/// default such as `0.94` matches the example's `0.94`.
fn number_text(value: f64) -> String {
    let rounded = (value * 1_000_000.0).round() / 1_000_000.0;
    if rounded == 0.0 {
        "0".to_string()
    } else {
        format!("{rounded}")
    }
}

fn flatten_toml(value: &toml::Value, prefix: &str, out: &mut BTreeMap<String, String>) {
    match value {
        toml::Value::Table(table) => {
            for (key, value) in table {
                let path = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                flatten_toml(value, &path, out);
            }
        }
        toml::Value::Array(items) if items.is_empty() => {
            out.insert(prefix.to_string(), "[]".to_string());
        }
        toml::Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                flatten_toml(item, &format!("{prefix}.{index}"), out);
            }
        }
        toml::Value::String(text) if text.starts_with('#') => {
            // Colours are case-insensitive; the parser normalises them.
            out.insert(prefix.to_string(), text.to_ascii_uppercase());
        }
        toml::Value::String(text) => {
            out.insert(prefix.to_string(), text.clone());
        }
        toml::Value::Integer(value) => {
            out.insert(prefix.to_string(), number_text(*value as f64));
        }
        toml::Value::Float(value) => {
            out.insert(prefix.to_string(), number_text(*value));
        }
        other => {
            out.insert(prefix.to_string(), other.to_string());
        }
    }
}

#[test]
fn shipped_example_config_matches_defaults_strictly() {
    let source = include_str!("../../../../config/niri-xmb.toml.example");
    let example: toml::Value = toml::from_str(source).unwrap();
    let defaults = toml::Value::try_from(Config::default()).unwrap();
    let mut example_fields = BTreeMap::new();
    flatten_toml(&example, "", &mut example_fields);
    let mut default_fields = BTreeMap::new();
    flatten_toml(&defaults, "", &mut default_fields);

    let differences = example_fields
        .iter()
        .filter_map(|(path, value)| {
            let default = default_fields
                .get(path)
                .map(String::as_str)
                .unwrap_or("<unset>");
            (default != value).then_some((path.as_str(), value.as_str(), default))
        })
        .collect::<Vec<_>>();
    assert!(
        differences.is_empty(),
        "shipped example drifted from Config::default: {differences:?}"
    );

    let parsed = Config::from_toml_str(source, Path::new(".")).unwrap();
    assert_eq!(
        serde_json::to_value(&parsed).unwrap(),
        serde_json::to_value(Config::default()).unwrap(),
        "parsing shipped example must produce the exact same effective JSON as Config::default()"
    );
}

pub(super) fn load_source(config_source: &str, theme_source: Option<&str>) -> Result<Config> {
    static TEMP_DIR_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let sequence = TEMP_DIR_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "niri-xmb-config-test-{}-{sequence}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let config_path = dir.join("config.toml");
    std::fs::write(&config_path, config_source).unwrap();
    if let Some(theme_source) = theme_source {
        std::fs::write(dir.join("theme.toml"), theme_source).unwrap();
    }
    let result = Config::load(&config_path);
    std::fs::remove_dir_all(&dir).ok();
    result
}

#[test]
fn default_config_round_trips() {
    let encoded = toml::to_string_pretty(&Config::default()).unwrap();
    toml::from_str::<Config>(&encoded).unwrap();
}

#[test]
fn background_mode_defaults_to_radial() {
    let config = Config::default();
    assert_eq!(config.style.background_mode, BackgroundMode::Radial);
    assert_eq!(config.style.background_angle, 180.0);
    let parsed = toml::from_str::<Config>("[style]\n").unwrap();
    assert_eq!(parsed.style.background_mode, BackgroundMode::Radial);
    assert_eq!(parsed.style.background_angle, 180.0);
}

#[test]
fn background_angle_is_validated_at_the_config_boundary() {
    for angle in [-0.1, 360.1, f32::NAN, f32::INFINITY] {
        let mut config = Config::default();
        config.style.background_angle = angle;
        assert!(
            config.validate().is_err(),
            "angle {angle:?} must be rejected"
        );
    }
    for angle in [0.0, 180.0, 360.0] {
        let mut config = Config::default();
        config.style.background_angle = angle;
        config.validate().unwrap();
    }
}

#[test]
fn background_mode_theme_keys_merge_with_the_base_style() {
    let config = load_source(
        "theme = \"theme.toml\"\n[style]\nbackground_mode = \"flat\"\nbackground_angle = 90\n",
        Some("[style]\nbackground_mode = \"radial\"\nbackground_angle = 270\n"),
    )
    .unwrap();
    assert_eq!(config.style.background_mode, BackgroundMode::Radial);
    assert_eq!(config.style.background_angle, 270.0);
}

#[test]
fn shipped_example_config_parses() {
    let source = include_str!("../../../../config/niri-xmb.toml.example");
    let config = toml::from_str::<Config>(source).unwrap();
    config.validate().unwrap();
    // The example must not name this developer's connectors: a copied
    // config has to auto-detect bars on whatever monitors the user has.
    assert!(config.bars_enabled);
    assert!(
        config.bars.is_empty(),
        "shipped example must not pin [[bars]] to specific connectors"
    );
}

#[test]
fn popup_lengths_accept_pixels_and_percentages() {
    let config = toml::from_str::<Config>(
        r#"
            [popup]
            width = "80%"
            height = 720
            fixed_x = "12.5%"
            fixed_y = -24
            canvas_width = "18%"
            canvas_height = 190.5

            [[popup.placements]]
            output = "HDMI-A-1"
            margin = "3%"
            "#,
    )
    .unwrap();

    assert_eq!(config.popup.width.resolve(1000.0), 800.0);
    assert_eq!(config.popup.height.resolve(1000.0), 720.0);
    assert_eq!(config.popup.fixed_x.resolve(800.0), 100.0);
    assert_eq!(config.popup.fixed_y.resolve(800.0), -24.0);
    assert_eq!(config.popup.canvas_width.resolve(1000.0), 180.0);
    assert_eq!(config.popup.canvas_height.resolve(1000.0), 190.5);
    assert_eq!(config.popup.placements[0].margin.resolve(1000.0), 30.0);
}

#[test]
fn urgent_window_ring_is_configurable() {
    let config = toml::from_str::<Config>(
        r##"
            [style]
            urgent = "#ff112233"
            show_urgent_ring = false
            urgent_ring_width = 3.5
            urgent_ring_padding = 6.0
            "##,
    )
    .unwrap();

    assert_eq!(config.style.urgent.to_string(), "#FF112233");
    assert_eq!(config.style.urgent_ring_width, 3.5);
    assert_eq!(config.style.urgent_ring_padding, 6.0);
}

#[test]
fn legacy_urgent_ring_switch_maps_to_none() {
    // The deprecated switch suppressed the ring preset; that combination
    // keeps its meaning instead of starting to draw a ring.
    let mut config = toml::from_str::<Config>(
        r#"
            [style]
            urgent_indicator = "ring"
            show_urgent_ring = false
            "#,
    )
    .unwrap();
    config.reconcile_legacy_switches();
    assert_eq!(config.style.urgent_indicator, UrgentIndicator::None);

    // An explicit false with any other preset changes nothing, and the
    // switch is consumed either way.
    let mut config = toml::from_str::<Config>(
        r#"
            [style]
            urgent_indicator = "glow"
            show_urgent_ring = false
            "#,
    )
    .unwrap();
    config.reconcile_legacy_switches();
    assert_eq!(config.style.urgent_indicator, UrgentIndicator::Glow);
    assert_eq!(config.style.show_urgent_ring, None);

    // Omitting the switch leaves the ring preset active.
    let mut config = toml::from_str::<Config>("[style]\nurgent_indicator = \"ring\"\n").unwrap();
    config.reconcile_legacy_switches();
    assert_eq!(config.style.urgent_indicator, UrgentIndicator::Ring);
}

#[test]
fn urgent_indicator_presets_parse() {
    for (name, expected) in [
        ("none", UrgentIndicator::None),
        ("ring", UrgentIndicator::Ring),
        ("glow", UrgentIndicator::Glow),
        ("badge", UrgentIndicator::Badge),
    ] {
        let config =
            toml::from_str::<Config>(&format!("[style]\nurgent_indicator = \"{name}\"\n")).unwrap();
        assert_eq!(config.style.urgent_indicator, expected);
    }
}

#[test]
fn invalid_popup_percentage_is_rejected() {
    let error = toml::from_str::<Config>(
        r#"
            [popup]
            width = "mostly"
            "#,
    )
    .expect_err("non-percentage length string should fail");

    assert!(error.to_string().contains("percentage"));
}

#[test]
fn semantic_validation_rejects_unsafe_dimensions_and_invalid_colors() {
    let config = toml::from_str::<Config>(
        r##"
            [[bars]]
            output = "eDP-1"
            width = 9000
            "##,
    )
    .unwrap();

    let error = config.validate().unwrap_err().to_string();
    assert!(error.contains("bars[0].width"), "unexpected error: {error}");

    let config = toml::from_str::<Config>(
        r#"
            [[bars]]
            output = "eDP-1"
            edge = "top"
            height = 513
            "#,
    )
    .unwrap();
    let error = config.validate().unwrap_err().to_string();
    assert!(
        error.contains("bars[0].height"),
        "unexpected error: {error}"
    );

    let config = toml::from_str::<Config>(
        r#"
            [[bars]]
            output = "eDP-1"
            edge = "left"
            width = 513
            "#,
    )
    .unwrap();
    let error = config.validate().unwrap_err().to_string();
    assert!(error.contains("bars[0].width"), "unexpected error: {error}");
}

#[test]
fn validate_all_collects_every_error_and_validate_reports_the_first() {
    let config = Config {
        bars: vec![
            BarConfig {
                output: String::new(),
                width: 9000,
                ..BarConfig::default()
            },
            BarConfig {
                output: "eDP-1".to_string(),
                ..BarConfig::default()
            },
            BarConfig {
                output: "eDP-1".to_string(),
                ..BarConfig::default()
            },
        ],
        animation: AnimationConfig {
            open_scale: 0.0,
            ..AnimationConfig::default()
        },
        ..Config::default()
    };

    let errors = config.validate_all();
    assert!(
        errors
            .iter()
            .any(|error| error.contains("bars[0].output must be a nonempty output name")),
        "{errors:?}"
    );
    assert!(
        errors.iter().any(|error| error.contains("bars[0].width")),
        "{errors:?}"
    );
    assert!(
        errors
            .iter()
            .any(|error| error.contains("bars[2].output duplicates")),
        "{errors:?}"
    );
    assert!(
        errors
            .iter()
            .any(|error| error.contains("animation.open_scale")),
        "{errors:?}"
    );
    assert_eq!(config.validate().unwrap_err().to_string(), errors[0]);
}

#[test]
fn semantic_validation_rejects_duplicate_outputs_and_placements() {
    let config = toml::from_str::<Config>(
        r#"
            [[bars]]
            output = "eDP-1"

            [[bars]]
            output = "eDP-1"
            "#,
    )
    .unwrap();
    let error = config.validate().unwrap_err().to_string();
    assert!(
        error.contains("duplicates output"),
        "unexpected error: {error}"
    );

    let config = toml::from_str::<Config>(
        r#"
            [[popup.placements]]
            output = "eDP-1"

            [[popup.placements]]
            output = "eDP-1"
            "#,
    )
    .unwrap();
    let error = config.validate().unwrap_err().to_string();
    assert!(
        error.contains("popup.placements[1].output duplicates"),
        "unexpected error: {error}"
    );
}

#[test]
fn semantic_validation_rejects_nonfinite_and_out_of_range_values() {
    let mut config = Config::default();
    config.animation.panel_ms = f32::NAN;
    let error = config.validate().unwrap_err().to_string();
    assert!(error.contains("animation.panel_ms"));

    config = Config::default();
    config.popup.width = ConfigLength::Percent(101.0);
    let error = config.validate().unwrap_err().to_string();
    assert!(error.contains("popup.width"));

    config = Config::default();
    config.popup.fixed_x = ConfigLength::Percent(-25.0);
    config.validate().unwrap();
}

#[test]
fn merge_style_overrides_only_theme_keys() {
    let mut base = toml::Value::try_from(StyleConfig::default()).unwrap();
    let theme: toml::Value = toml::from_str(
        r##"
            accent = "#ff112233"
            text = "#ff445566"
            "##,
    )
    .unwrap();

    merge_style(&mut base, &theme);

    let base_table = base.as_table().unwrap();
    assert_eq!(
        base_table.get("accent").unwrap().as_str().unwrap(),
        "#ff112233"
    );
    assert_eq!(
        base_table.get("text").unwrap().as_str().unwrap(),
        "#ff445566"
    );
    // Untouched fields keep the base's values.
    let defaults = StyleConfig::default();
    assert!(
        base_table
            .get("background")
            .unwrap()
            .as_str()
            .unwrap()
            .eq_ignore_ascii_case(&defaults.background.to_string()),
    );
    assert_eq!(
        base_table.get("radius").unwrap().as_float().unwrap(),
        defaults.radius as f64
    );
}

#[test]
fn absent_theme_field_behaves_as_before() {
    let source = include_str!("../../../../config/niri-xmb.toml.example");
    let config = toml::from_str::<Config>(source).unwrap();
    assert!(config.theme.is_none());
}

#[test]
fn resolve_theme_path_handles_tilde_and_relative() {
    let config_dir = Path::new("/home/user/.config/niri-xmb");

    let relative = resolve_theme_path("themes/dank.toml", config_dir);
    assert_eq!(relative, config_dir.join("themes/dank.toml"));

    let absolute = resolve_theme_path("/etc/niri-xmb/theme.toml", config_dir);
    assert_eq!(absolute, PathBuf::from("/etc/niri-xmb/theme.toml"));

    if let Some(home) = std::env::var_os("HOME") {
        let tilde = resolve_theme_path("~/themes/dank.toml", config_dir);
        assert_eq!(tilde, PathBuf::from(home).join("themes/dank.toml"));
    }
}

#[test]
fn missing_theme_file_errors() {
    let dir = std::env::temp_dir().join(format!(
        "niri-xmb-config-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let config_path = dir.join("config.toml");
    std::fs::write(&config_path, "theme = \"does-not-exist.toml\"\n").unwrap();

    let result = Config::load(&config_path);

    std::fs::remove_dir_all(&dir).ok();

    let err = result.expect_err("missing theme file should error");
    let message = format!("{err:#}");
    assert!(
        message.contains("failed to read theme"),
        "unexpected error message: {message}"
    );
}

#[test]
fn referenced_theme_requires_a_style_table() {
    let error =
        load_source("theme = \"theme.toml\"\n", Some("accent = \"#ff112233\"\n")).unwrap_err();
    let message = format!("{error:#}");
    assert!(message.contains("missing required [style]"), "{message}");
}

#[test]
fn referenced_theme_rejects_wrong_style_type_and_unknown_keys() {
    let error = load_source("theme = \"theme.toml\"\n", Some("style = \"dark\"\n")).unwrap_err();
    let message = format!("{error:#}");
    assert!(message.contains("style must be a table"), "{message}");

    let error = load_source(
        "theme = \"theme.toml\"\n",
        Some("[style]\naccent = \"#ff112233\"\naccentt = \"#ff112233\"\n"),
    )
    .unwrap_err();
    let message = format!("{error:#}");
    assert!(
        message.contains("unknown style key style.accentt"),
        "{message}"
    );
}

#[test]
fn referenced_theme_rejects_invalid_color_and_top_level_keys() {
    let error = load_source(
        "theme = \"theme.toml\"\n",
        Some("[style]\naccent = \"blue\"\n"),
    )
    .unwrap_err();
    let message = format!("{error:#}");
    assert!(
        message.contains("invalid") || message.contains("style"),
        "{message}"
    );

    let error = load_source(
        "theme = \"theme.toml\"\n",
        Some("name = \"test\"\n[style]\naccent = \"#ff112233\"\n"),
    )
    .unwrap_err();
    let message = format!("{error:#}");
    assert!(message.contains("unsupported top-level key"), "{message}");
}

#[test]
fn config_load_runs_semantic_validation() {
    let error = load_source(
        r#"
            [[bars]]
            output = "eDP-1"
            height = 0
            "#,
        None,
    )
    .unwrap_err();
    let message = format!("{error:#}");
    assert!(message.contains("bars[0].height"), "{message}");
}

#[test]
fn shipped_themes_parse_and_merge() {
    let themes_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../themes");
    let mut theme_paths: Vec<PathBuf> = std::fs::read_dir(&themes_dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "toml"))
        .collect();
    theme_paths.sort();
    assert!(
        !theme_paths.is_empty(),
        "expected shipped themes in {}",
        themes_dir.display()
    );

    let defaults_value = toml::Value::try_from(StyleConfig::default()).unwrap();
    let mut default_fields = BTreeMap::new();
    flatten_toml(&defaults_value, "", &mut default_fields);

    for path in theme_paths {
        let file_name = path.file_name().unwrap().to_str().unwrap();
        let theme_source = std::fs::read_to_string(&path).unwrap();
        let theme_value: toml::Value = toml::from_str(&theme_source).unwrap();
        let theme_style = theme_value.get("style").expect("theme has [style] table");
        let mut expected_fields = BTreeMap::new();
        flatten_toml(theme_style, "", &mut expected_fields);
        assert!(
            !expected_fields.is_empty(),
            "shipped theme {file_name} must author style keys"
        );

        let config =
            Config::from_toml_str(&format!("theme = {file_name:?}\n"), &themes_dir).unwrap();
        let merged_value = toml::Value::try_from(&config.style).unwrap();
        let mut merged_fields = BTreeMap::new();
        flatten_toml(&merged_value, "", &mut merged_fields);

        for (key, expected) in &expected_fields {
            assert_eq!(
                merged_fields.get(key),
                Some(expected),
                "shipped theme {file_name} key style.{key} did not take effect"
            );
        }
        // Unauthored layout keys keep their defaults.
        for (key, default) in &default_fields {
            if !expected_fields.contains_key(key) {
                assert_eq!(
                    merged_fields.get(key),
                    Some(default),
                    "shipped theme {file_name} unexpectedly altered unauthored style.{key}"
                );
            }
        }
    }
}

#[test]
fn non_color_theme_keys_merge_and_validate() {
    let config = load_source(
        "theme = \"theme.toml\"\n[style]\nradius = 4.0\nborder_width = 1.0\n",
        Some(
            "[style]\nradius = 12.0\nborder_width = 2.5\ndim_alpha = 0.6\n\
             background_mode = \"linear\"\nbackground_angle = 45.0\n",
        ),
    )
    .unwrap();
    assert_eq!(config.style.radius, 12.0);
    assert_eq!(config.style.border_width, 2.5);
    assert_eq!(config.style.dim_alpha, 0.6);
    assert_eq!(config.style.background_mode, BackgroundMode::Linear);
    assert_eq!(config.style.background_angle, 45.0);
}

#[test]
fn from_effective_json_value_preserves_style_edits_and_validates() {
    let dir = std::env::temp_dir().join(format!(
        "niri-xmb-config-effective-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let theme_path = dir.join("theme.toml");
    std::fs::write(&theme_path, "[style]\naccent = \"#ff112233\"\n").unwrap();

    let mut config = Config {
        theme: Some(theme_path.to_string_lossy().into_owned()),
        ..Config::default()
    };
    config.style.accent = StyleColor::parse("#ffabcdef").unwrap();
    config.style.show_urgent_ring = Some(false);
    config.style.urgent_indicator = UrgentIndicator::Ring;
    let json = serde_json::to_value(&config).unwrap();

    // `from_json_value` re-applies the on-disk theme file over `style.accent`.
    let from_disk = Config::from_json_value(&json, &dir).unwrap();
    assert_eq!(
        from_disk.style.accent,
        StyleColor::parse("#ff112233").unwrap()
    );

    // `from_effective_json_value` keeps the edited effective style untouched.
    let effective = Config::from_effective_json_value(&json).unwrap();
    assert_eq!(
        effective.style.accent,
        StyleColor::parse("#ffabcdef").unwrap()
    );
    assert_eq!(effective.style.urgent_indicator, UrgentIndicator::None);

    // Empty theme reference and invalid fields are still rejected.
    let mut bad_theme = config.clone();
    bad_theme.theme = Some("   ".into());
    let err =
        Config::from_effective_json_value(&serde_json::to_value(&bad_theme).unwrap()).unwrap_err();
    assert!(format!("{err:#}").contains("theme must not be empty"));

    let mut bad_field = config;
    bad_field.animation.open_scale = 0.0;
    let err =
        Config::from_effective_json_value(&serde_json::to_value(&bad_field).unwrap()).unwrap_err();
    assert!(format!("{err:#}").contains("animation.open_scale"));

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn load_returns_defaults_only_for_truly_absent_path_and_errors_on_broken_symlink() {
    let dir = std::env::temp_dir().join(format!(
        "niri-xmb-config-symlink-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();

    // Absent file returns defaults.
    let missing = dir.join("absent.toml");
    let loaded = Config::load(&missing).unwrap();
    assert!(loaded.bars_enabled);

    // Broken symlink fails with an error naming the path.
    let broken_link = dir.join("broken.toml");
    std::os::unix::fs::symlink(dir.join("no-such-target.toml"), &broken_link).unwrap();
    let err = Config::load(&broken_link).expect_err("broken symlink must fail");
    let message = format!("{err:#}");
    assert!(
        message.contains(&broken_link.display().to_string()),
        "expected path in error: {message}"
    );

    // Unreadable path (directory) fails with an error naming the path.
    let subdir = dir.join("dir-as-config");
    std::fs::create_dir_all(&subdir).unwrap();
    let err = Config::load(&subdir).expect_err("directory at config path must fail");
    let message = format!("{err:#}");
    assert!(
        message.contains(&subdir.display().to_string()),
        "expected path in error: {message}"
    );

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn json_resolution_matches_daemon_theme_merge() {
    let dir = std::env::temp_dir().join(format!(
        "niri-xmb-config-json-theme-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let config_path = dir.join("config.toml");
    let theme_path = dir.join("theme.toml");
    std::fs::write(&theme_path, "[style]\nbackground = \"#ff112233\"\n").unwrap();
    let source = "theme = \"theme.toml\"\n[style]\nbackground = \"#ffabcdef\"\n";
    std::fs::write(&config_path, source).unwrap();
    let daemon = Config::load(&config_path).unwrap();
    let json = serde_json::to_value(toml::from_str::<Config>(source).unwrap()).unwrap();
    let preview = Config::from_json_value(&json, &dir).unwrap();
    assert_eq!(preview.style.background, daemon.style.background);
    assert_eq!(
        preview.style.background,
        StyleColor::parse("#ff112233").unwrap()
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn load_drops_legacy_v040_multi_activator_modsets_while_strict_parse_rejects_them() {
    let dir = std::env::temp_dir().join(format!(
        "niri-xmb-config-legacy-modsets-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let config_path = dir.join("config.toml");
    let source = r#"
[gamepad]
enabled = true

[[gamepad.navi.modset]]
activator = ["BTN_TL"]
[gamepad.navi.modset.bindings]
BTN_DPAD_LEFT = "niri.focus-workspace-prev"

[[gamepad.navi.modset]]
activator = ["BTN_TR"]
[gamepad.navi.modset.bindings]
BTN_DPAD_RIGHT = "niri.move-window-workspace-next"

[[gamepad.navi.modset]]
activator = ["BTN_TL", "BTN_TR"]
[gamepad.navi.modset.bindings]
BTN_DPAD_UP = "niri.move-window-workspace-prev"

[[gamepad.navi.modset]]
activator = ["ABS_Z", "ABS_RZ"]
[gamepad.navi.modset.bindings]
BTN_SOUTH = "niri.focus-monitor-next"
"#;
    std::fs::write(&config_path, source).unwrap();

    // Disk load keeps the LB+RB chord (both are modset keys) and drops the
    // LT Pull+RT Pull chord (neither is), so upgraded daemons keep starting.
    let loaded = Config::load(&config_path).expect("v0.4.0 config must load");
    assert_eq!(loaded.gamepad.navi.modset.len(), 3);
    assert_eq!(loaded.gamepad.navi.modset[0].activator, ["BTN_TL"]);
    assert_eq!(loaded.gamepad.navi.modset[1].activator, ["BTN_TR"]);
    assert_eq!(
        loaded.gamepad.navi.modset[2].activator,
        ["BTN_TL", "BTN_TR"]
    );

    // Strict parsing (used by Studio validation) still rejects the loose chord.
    let err = format!(
        "{:#}",
        Config::from_toml_str(source, &dir).expect_err("strict parse must reject a loose chord")
    );
    assert!(err.contains("is not a modset key"), "{err}");
    std::fs::remove_dir_all(&dir).ok();
}

/// v0.4.0 loaded a monitor's make and model as an output name and never
/// matched it, so such an entry must not stop an upgraded daemon.
#[test]
fn load_drops_spaced_output_names_while_strict_parse_rejects_them() {
    let source = r#"
[[bars]]
output = "Dell Inc. U2720Q"
[[bars]]
output = "DP-1"
[[popup.placements]]
output = "Dell Inc. U2720Q"
[[popup.placements]]
output = "DP-1"
"#;
    let loaded = load_source(source, None).expect("v0.4.0 config must load");
    let bars: Vec<_> = loaded.bars.iter().map(|bar| &bar.output).collect();
    let placements: Vec<_> = loaded.popup.placements.iter().map(|p| &p.output).collect();
    assert_eq!(bars, ["DP-1"]);
    assert_eq!(placements, ["DP-1"]);

    let strict = toml::from_str::<Config>(source).unwrap().validate_all();
    for field in ["bars[0].output", "popup.placements[0].output"] {
        assert!(
            strict
                .iter()
                .any(|error| error.starts_with(field) && error.contains("without whitespace")),
            "{strict:?}"
        );
    }

    // Names v0.4.0 refused still stop the load.
    let too_long = format!("{} 1", "x".repeat(254));
    for name in [" DP-1", "DP\\t1", "DP\\n1", "DP\\u0007 1", &too_long] {
        for section in ["bars", "popup.placements"] {
            let source = format!("[[{section}]]\noutput = \"{name}\"\n");
            let error = format!("{:#}", load_source(&source, None).expect_err(name));
            assert!(error.contains(&format!("{section}[0].output")), "{error}");
        }
    }
}

/// Config and control commands must agree on what names an output.
#[test]
fn config_and_control_commands_accept_the_same_output_names() {
    use crate::control_protocol::{ControlCommand, validate_command};

    let long = "x".repeat(255);
    let too_long = "x".repeat(256);
    for (name, accepted) in [
        ("DP-1", true),
        ("Virtual-1", true),
        (long.as_str(), true),
        ("", false),
        (" DP-1", false),
        ("DP 1", false),
        ("DP\t1", false),
        ("DP\u{a0}1", false),
        ("DP\u{7}1", false),
        (too_long.as_str(), false),
    ] {
        let command = ControlCommand::Snapshot {
            output: Some(name.into()),
        };
        assert_eq!(is_output_name(name), accepted, "{name:?}");
        assert_eq!(validate_command(&command).is_ok(), accepted, "{name:?}");
    }
}

/// Colours are parsed once at load, so an invalid one is refused there
/// rather than silently becoming black at render time.
#[test]
fn invalid_colours_are_refused_at_load() {
    assert!(toml::from_str::<Config>("[style]\naccent = \"1e1e2e\"\n").is_err());
    assert!(toml::from_str::<Config>("[style]\naccent = \"#12345\"\n").is_err());
    assert!(toml::from_str::<Config>("[style]\naccent = \"#gggggg\"\n").is_err());
    assert!(toml::from_str::<Config>("[style]\naccent = \"#1e1e2e\"\n").is_ok());
    assert!(toml::from_str::<Config>("[style]\naccent = \"#ff1e1e2e\"\n").is_ok());
}
#[test]
fn slider_typical_ranges_centre_their_daemon_defaults() {
    use slider_typical as typical;
    use std::ops::RangeInclusive;
    let config = Config::default();
    let style = &config.style;
    let pointer = &config.gamepad.navi.pointer;
    let accel = &pointer.accel;
    let bar = BarConfig::default();
    // A slider's typical range must contain the daemon default and leave
    // it between a quarter and three quarters of the bar, so the studio's
    // soft range cannot drift away from the tuned default.
    let cases: &[(&str, RangeInclusive<f64>, f64)] = &[
        (
            "style.panel_radius",
            typical::STYLE_PANEL_RADIUS,
            f64::from(style.panel_radius),
        ),
        (
            "style.border_width",
            typical::STYLE_BORDER_WIDTH,
            f64::from(style.border_width),
        ),
        (
            "style.panel_padding",
            typical::STYLE_PANEL_PADDING,
            f64::from(style.panel_padding),
        ),
        (
            "style.shadow_offset",
            typical::STYLE_SHADOW_OFFSET,
            f64::from(style.shadow_offset),
        ),
        (
            "style.shadow_spread",
            typical::STYLE_SHADOW_SPREAD,
            f64::from(style.shadow_spread),
        ),
        (
            "style.dim_alpha",
            typical::STYLE_DIM_ALPHA,
            f64::from(style.dim_alpha) * 100.0,
        ),
        (
            "style.radius",
            typical::STYLE_RADIUS,
            f64::from(style.radius),
        ),
        (
            "style.empty_dot_radius",
            typical::STYLE_EMPTY_DOT_RADIUS,
            f64::from(style.empty_dot_radius),
        ),
        (
            "style.icon_size",
            typical::STYLE_ICON_SIZE,
            f64::from(style.icon_size),
        ),
        (
            "style.icon_size_focused",
            typical::STYLE_ICON_SIZE_FOCUSED,
            f64::from(style.icon_size_focused),
        ),
        (
            "style.label_font_size",
            typical::STYLE_LABEL_FONT_SIZE,
            f64::from(style.label_font_size),
        ),
        (
            "style.title_font_size",
            typical::STYLE_TITLE_FONT_SIZE,
            f64::from(style.title_font_size),
        ),
        ("style.gap", typical::STYLE_GAP, f64::from(style.gap)),
        (
            "style.canvas_gap",
            typical::STYLE_CANVAS_GAP,
            f64::from(style.canvas_gap),
        ),
        (
            "style.column_gap",
            typical::STYLE_COLUMN_GAP,
            f64::from(style.column_gap),
        ),
        (
            "style.stack_gap",
            typical::STYLE_STACK_GAP,
            f64::from(style.stack_gap),
        ),
        (
            "style.row_gap",
            typical::STYLE_ROW_GAP,
            f64::from(style.row_gap),
        ),
        (
            "style.urgent_ring_width",
            typical::STYLE_URGENT_RING_WIDTH,
            f64::from(style.urgent_ring_width),
        ),
        (
            "style.urgent_ring_padding",
            typical::STYLE_URGENT_RING_PADDING,
            f64::from(style.urgent_ring_padding),
        ),
        (
            "style.urgent_glow_spread",
            typical::STYLE_URGENT_GLOW_SPREAD,
            f64::from(style.urgent_glow_spread),
        ),
        (
            "style.urgent_glow_alpha",
            typical::STYLE_URGENT_GLOW_ALPHA,
            f64::from(style.urgent_glow_alpha) * 100.0,
        ),
        (
            "style.urgent_badge_radius",
            typical::STYLE_URGENT_BADGE_RADIUS,
            f64::from(style.urgent_badge_radius),
        ),
        (
            "style.background_angle",
            typical::STYLE_BACKGROUND_ANGLE,
            f64::from(style.background_angle),
        ),
        (
            "popup.follow_delay_ms",
            typical::POPUP_FOLLOW_DELAY,
            config.popup.follow_delay_ms as f64,
        ),
        (
            "peek.duration_ms",
            typical::PEEK_DURATION,
            config.peek.duration_ms as f64,
        ),
        (
            "peek.click_through_delay_ms",
            typical::PEEK_ARM_GRACE,
            config.peek.click_through_delay_ms as f64,
        ),
        (
            "peek.pointer_leave_delay_ms",
            typical::PEEK_DEMOTE,
            config.peek.pointer_leave_delay_ms as f64,
        ),
        (
            "animation.panel_ms",
            typical::ANIMATION_PANEL,
            f64::from(config.animation.panel_ms),
        ),
        (
            "animation.emphasis_ms",
            typical::ANIMATION_EMPHASIS,
            f64::from(config.animation.emphasis_ms),
        ),
        (
            "animation.scroll_ms",
            typical::ANIMATION_SCROLL,
            f64::from(config.animation.scroll_ms),
        ),
        (
            "animation.open_scale",
            typical::ANIMATION_OPEN_SCALE,
            f64::from(config.animation.open_scale),
        ),
        (
            "behavior.popup_grab_region",
            typical::BEHAVIOR_GRAB_REGION,
            config.behavior.popup_grab_region,
        ),
        (
            "behavior.drag_threshold",
            typical::BEHAVIOR_DRAG_THRESHOLD,
            config.behavior.drag_threshold,
        ),
        ("bars.width", typical::BAR_WIDTH, f64::from(bar.width)),
        ("bars.height", typical::BAR_HEIGHT, f64::from(bar.height)),
        ("bars.margin", typical::BAR_MARGIN, f64::from(bar.margin)),
        ("bars.offset", typical::BAR_OFFSET, f64::from(bar.offset)),
        (
            "bars.scroll_repeat_ms",
            typical::BAR_SCROLL_REPEAT,
            bar.scroll_repeat_ms as f64,
        ),
        (
            "gamepad.navi.pointer.deadzone",
            typical::NAVI_DEADZONE,
            f64::from(pointer.deadzone) * 100.0,
        ),
        (
            "gamepad.navi.pointer.curve",
            typical::NAVI_CURVE,
            f64::from(pointer.curve),
        ),
        (
            "gamepad.navi.pointer.trigger_curve",
            typical::NAVI_TRIGGER_CURVE,
            f64::from(pointer.trigger_curve),
        ),
        (
            "gamepad.navi.pointer.speed",
            typical::NAVI_SPEED,
            f64::from(pointer.speed),
        ),
        (
            "gamepad.navi.pointer.max_step",
            typical::NAVI_MAX_STEP,
            f64::from(pointer.max_step),
        ),
        (
            "gamepad.navi.pointer.scroll_speed",
            typical::NAVI_SCROLL_SPEED,
            f64::from(pointer.scroll_speed),
        ),
        (
            "gamepad.navi.pointer.trigger_threshold",
            typical::NAVI_TRIGGER_THRESHOLD,
            f64::from(pointer.trigger_threshold) * 100.0,
        ),
        (
            "gamepad.navi.pointer.accel.decel_floor",
            typical::NAVI_DECEL_FLOOR,
            f64::from(accel.decel_floor),
        ),
        (
            "gamepad.navi.pointer.accel.boost_cap",
            typical::NAVI_BOOST_CAP,
            f64::from(accel.boost_cap),
        ),
        (
            "gamepad.navi.pointer.accel.smoothing_ms",
            typical::NAVI_SMOOTHING,
            f64::from(accel.smoothing_ms),
        ),
    ];
    for (name, typical, default) in cases {
        assert!(
            typical.contains(default),
            "{name}: default {default} is outside the typical range {typical:?}"
        );
        let fraction = (default - typical.start()) / (typical.end() - typical.start());
        assert!(
            (0.25..=0.75).contains(&fraction),
            "{name}: default {default} sits at {:.0}% of {typical:?}",
            fraction * 100.0
        );
    }
}

#[test]
fn renamed_keys_are_rejected_as_unknown_fields_and_new_keys_load() {
    for (table, old, new, value) in [
        ("peek", "pointer_promote", "pointer_takeover", "true"),
        ("peek", "arm_grace_ms", "click_through_delay_ms", "500"),
        ("peek", "demote_ms", "pointer_leave_delay_ms", "1500"),
        ("peek", "move_popup", "border_drag", "true"),
        ("behavior", "move_popup", "border_drag", "true"),
        ("gamepad", "hints", "button_glyphs", "'auto'"),
        (
            "gamepad.navi.pointer",
            "trigger_full_pull",
            "full_pull",
            "0.9",
        ),
        (
            "gamepad.navi.pointer",
            "scroll_trigger_full_pull",
            "scroll_full_pull",
            "0.9",
        ),
    ] {
        let old_source = format!("[{table}]\n{old} = {value}\n");
        let error = format!(
            "{:#}",
            Config::from_toml_str(&old_source, Path::new(".")).unwrap_err()
        );
        assert!(
            error.contains(&format!("unknown field `{old}`")),
            "{table}.{old}: {error}"
        );
        let new_source = format!("[{table}]\n{new} = {value}\n");
        Config::from_toml_str(&new_source, Path::new(".")).expect("new key loads");
    }
}

#[test]
fn panel_alias_loads_and_serializes_as_popup() {
    let source = r#"
        [panel]
        outputs = "focused"
        show_labels = true

        [[panel.placements]]
        output = "DP-1"
        x = "left"
        y = "top"
        margin = 24.0
    "#;
    let config = Config::from_toml_str(source, Path::new(".")).unwrap();
    assert_eq!(config.popup.outputs, PopupOutputs::Focused);
    assert!(config.popup.show_labels);
    assert_eq!(config.popup.placements.len(), 1);
    assert_eq!(config.popup.placements[0].output, "DP-1");
    assert_eq!(config.popup.placements[0].x, AnchorX::Left);
    assert_eq!(config.popup.placements[0].y, AnchorY::Top);

    // Serialized output preserves `popup` for backward compatibility.
    let json = serde_json::to_value(&config).unwrap();
    assert!(json.get("popup").is_some());
    assert!(json.get("panel").is_none());
    assert_eq!(json["popup"]["outputs"], "focused");
}

#[test]
fn specifying_both_popup_and_panel_is_rejected() {
    let source = "[popup]\nshow_labels = true\n\n[panel]\nshow_titles = false\n";
    let err = Config::from_toml_str(source, Path::new(".")).unwrap_err();
    let msg = format!("{err:#}");
    assert!(
        msg.contains("both [popup] and [panel]"),
        "unexpected error: {msg}"
    );

    let err = load_source(source, None).unwrap_err();
    let msg = format!("{err:#}");
    assert!(
        msg.contains("both [popup] and [panel]"),
        "unexpected error: {msg}"
    );

    let json = serde_json::json!({
        "popup": { "show_labels": true },
        "panel": { "show_titles": false },
    });
    for result in [
        Config::from_json_value(&json, Path::new(".")),
        Config::from_effective_json_value(&json),
    ] {
        let msg = format!("{:#}", result.unwrap_err());
        assert!(
            msg.contains("both [popup] and [panel]"),
            "unexpected json error: {msg}"
        );
    }
}

#[test]
fn top_level_unknown_fields_are_rejected_across_all_loaders() {
    for (source, bad_key) in [
        ("[popupp]\nshow_labels = true\n", "popupp"),
        ("bar_enabled = false\n", "bar_enabled"),
    ] {
        let err = Config::from_toml_str(source, Path::new(".")).unwrap_err();
        let msg = format!("{err:#}");
        assert!(
            msg.contains(&format!("unknown field `{bad_key}`")),
            "{source}: {msg}"
        );

        let err = load_source(source, None).unwrap_err();
        let msg = format!("{err:#}");
        assert!(
            msg.contains(&format!("unknown field `{bad_key}`")),
            "{source}: {msg}"
        );
    }

    // Theme merging still works alongside deny_unknown_fields, and still rejects typos.
    let ok = load_source(
        "theme = \"theme.toml\"\n[panel]\nshow_labels = true\n",
        Some("[style]\naccent = \"#ff112233\"\n"),
    )
    .unwrap();
    assert!(ok.popup.show_labels);
    assert_eq!(ok.style.accent, StyleColor::parse("#ff112233").unwrap());

    let err = load_source(
        "theme = \"theme.toml\"\nbar_enabled = false\n",
        Some("[style]\naccent = \"#ff112233\"\n"),
    )
    .unwrap_err();
    assert!(format!("{err:#}").contains("unknown field `bar_enabled`"));

    // JSON loaders also reject unknown top-level keys.
    let mut json = serde_json::to_value(Config::default()).unwrap();
    json["bar_enabled"] = serde_json::json!(false);
    for result in [
        Config::from_json_value(&json, Path::new(".")),
        Config::from_effective_json_value(&json),
    ] {
        let msg = format!("{:#}", result.unwrap_err());
        assert!(
            msg.contains("unknown field `bar_enabled`"),
            "unexpected json error: {msg}"
        );
    }
}

/// The deprecated switch still loads from `[style]`, so a theme file that
/// carries it must not stop the daemon from starting.
#[test]
fn a_theme_may_carry_the_deprecated_urgent_ring_switch() {
    let config = load_source(
        "theme = \"theme.toml\"\n",
        Some("[style]\nurgent_indicator = \"ring\"\nshow_urgent_ring = false\n"),
    )
    .expect("a deprecated theme key loads");
    assert_eq!(config.style.urgent_indicator, UrgentIndicator::None);
}
