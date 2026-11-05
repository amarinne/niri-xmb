//! The offline command exercises the real config loader and shared popup renderer.
use std::process::Command;
use tiny_skia::{Color, Pixmap};

#[test]
fn offline_optics_use_supplied_pixels_and_solid_mode_discards_them() {
    let dir = std::env::temp_dir().join(format!("xmb-optical-cli-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let snapshot = dir.join("snapshot.json");
    std::fs::write(&snapshot, r#"{
        "focused_window":null,"outputs":[{"name":"test","width":640,"height":480,
        "workspaces":[{"id":1,"index":1,"name":"Desktop","active":true,"focused":true,"active_window":null}]}]
    }"#).unwrap();
    let config = dir.join("config.toml");
    let background = dir.join("background.png");
    let output = dir.join("popup.png");
    let mut image = Pixmap::new(64, 64).unwrap();
    let mut render = |value: u8, solid: bool| {
        std::fs::write(&config,format!("[style]\nglass_enabled=true\nglass_mode='dark'\nglass_reduce_transparency={solid}\n")).unwrap();
        image.fill(Color::from_rgba8(20, value, 90, 255));
        image.save_png(&background).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_niri-xmb"))
            .args([
                "--config",
                config.to_str().unwrap(),
                "render-popup",
                "--snapshot",
                snapshot.to_str().unwrap(),
                "--background",
                background.to_str().unwrap(),
                "--out",
                output.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        Pixmap::load_png(&output).unwrap()
    };
    let a = render(30, false);
    let b = render(100, false);
    assert_eq!((a.width(), a.height()), (b.width(), b.height()));
    assert_ne!(
        a.data(),
        b.data(),
        "the supplied backdrop changes the optical pixels"
    );
    let a = render(30, true);
    let b = render(100, true);
    assert_eq!(
        a.data(),
        b.data(),
        "solid mode does not retain captured imagery"
    );
    std::fs::remove_dir_all(dir).unwrap();
}
