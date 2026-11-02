// Mechanical rules: one small check per documented invariant or repeated
// mistake, ratcheted against a checked-in baseline.
//
// Run:      cargo test -p niri-xmb --test mechanical_rules
// Refreeze: UPDATE_RULES_BASELINE=1 cargo test -p niri-xmb --test mechanical_rules
mod mechanical_rules;

#[test]
fn rules_match_baseline() {
    mechanical_rules::assert_matches_baseline();
}
