// Mechanical rules: one small parser-based check per documented invariant or
// repeated mistake.
//
// Run: cargo test -p niri-xmb --test mechanical_rules_test
mod mechanical_rules;

#[test]
fn rules_pass() {
    mechanical_rules::assert_no_findings();
}
