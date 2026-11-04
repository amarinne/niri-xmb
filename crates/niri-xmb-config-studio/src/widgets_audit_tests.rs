use super::*;

#[test]
fn showing_a_slider_preserves_a_valid_value_between_slider_steps() {
    let ctx = egui::Context::default();
    let spec = NumericSpec::new(0.0, 100.0, 20.0..=80.0, 1.0, Unit::Percent);
    for initial in [0.535_f64, 0.019, 0.991] {
        let mut value = initial;
        for _ in 0..3 {
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    assert!(!numeric_slider_tracked(ui, &mut value, spec).0);
                });
            });
        }
        assert_eq!(
            value, initial,
            "viewing the editor must preserve the config"
        );
    }
}
