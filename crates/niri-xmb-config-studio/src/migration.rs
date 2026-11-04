//! Controller bindings migration shared by the studio load path.

use serde_json::Value;

/// Migrate the raw `[gamepad]` table and return its pre-migration JSON plus the
/// daemon's notes. Returns `None` when the table does not parse or when the
/// migrated result differs from the daemon's `config-json` output, so the studio
/// never invents a migration the daemon did not apply.
pub(super) fn migrated_gamepad(source: &str, migrated: &Value) -> Option<(Value, Vec<String>)> {
    let document: toml::Value = toml::from_str(source).ok()?;
    let table = document.get("gamepad")?.clone();
    let mut gamepad: niri_xmb::config::GamepadConfig = table.try_into().ok()?;
    let before = serde_json::to_value(&gamepad).ok()?;
    let notes = gamepad.migrate();
    let after = serde_json::to_value(&gamepad).ok()?;
    if !json_close(&after, migrated) {
        return None;
    }
    let mut before = before;
    align_close_numbers(&mut before, migrated);
    Some((before, notes))
}

/// Keep the on-disk decimal spelling for fields that did not change. Serde's
/// `f32` to JSON path can widen `0.05`; without this the baseline would show
/// dozens of no-op float edits beside the migration.
fn align_close_numbers(before: &mut Value, after: &Value) {
    match (&mut *before, after) {
        (Value::Number(left), Value::Number(right)) => {
            let (Some(left_value), Some(right_value)) = (left.as_f64(), right.as_f64()) else {
                return;
            };
            if (left_value - right_value).abs()
                <= 1e-6 * left_value.abs().max(right_value.abs()).max(1.0)
            {
                *before = after.clone();
            }
        }
        (Value::Array(left), Value::Array(right)) => {
            for (left, right) in left.iter_mut().zip(right) {
                align_close_numbers(left, right);
            }
        }
        (Value::Object(left), Value::Object(right)) => {
            for (key, left) in left.iter_mut() {
                if let Some(right) = right.get(key) {
                    align_close_numbers(left, right);
                }
            }
        }
        _ => {}
    }
}

/// Compare JSON values allowing for f32 rounding: the TOML parser keeps the
/// decimal text while serializing a struct can widen `0.05` to `0.050000001`.
fn json_close(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(left), Value::Number(right)) => {
            let (Some(left), Some(right)) = (left.as_f64(), right.as_f64()) else {
                return left == right;
            };
            (left - right).abs() <= 1e-6 * left.abs().max(right.abs()).max(1.0)
        }
        (Value::Array(left), Value::Array(right)) => {
            left.len() == right.len()
                && left
                    .iter()
                    .zip(right)
                    .all(|(left, right)| json_close(left, right))
        }
        (Value::Object(left), Value::Object(right)) => {
            left.len() == right.len()
                && left
                    .iter()
                    .all(|(key, left)| right.get(key).is_some_and(|right| json_close(left, right)))
        }
        _ => left == right,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrated_baseline_keeps_the_daemon_float_spelling() {
        let source = "[gamepad.navi.pointer]\ndecel_floor = 0.05\n";
        let mut gamepad = toml::from_str::<niri_xmb::config::Config>(source)
            .unwrap()
            .gamepad;
        assert!(gamepad.migrate().is_empty());
        let migrated: Value =
            serde_json::from_str(&serde_json::to_string(&gamepad).unwrap()).unwrap();
        let (before, notes) = migrated_gamepad(source, &migrated).unwrap();
        assert!(notes.is_empty());
        assert_eq!(
            before["navi"]["pointer"]["decel_floor"],
            migrated["navi"]["pointer"]["decel_floor"]
        );
    }
}
