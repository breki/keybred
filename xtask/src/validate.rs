use crate::helpers::tasks_config;
use rustbase_xtask::validate::{self, Plan};

fn plan(check: bool, skip: &[String]) -> Plan<'_> {
    Plan {
        check,
        skip,
        ..Plan::default()
    }
}

pub fn validate(check: bool, skip: &[String]) -> Result<(), String> {
    validate::run(&tasks_config(), plan(check, skip))
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;
    use rustbase_xtask::step::{self, Step};

    fn steps(
        check: bool,
        skip: &[String],
    ) -> Result<(Vec<Step>, Vec<&'static str>), String> {
        validate::steps(&tasks_config(), plan(check, skip))
    }

    #[test]
    fn every_step_hint_resolves_to_a_subcommand() {
        // Each Step's `cmd` is printed as the
        // `iterate with: cargo xtask <cmd>` hint on failure.
        // Resolve every one through the actual CLI so a renamed
        // or removed subcommand cannot leave the hint pointing at
        // a command that does not exist. `check` does not affect
        // the cmd strings, so either value exercises them all.
        let cli = crate::Cli::command();
        for step in steps(false, &[]).unwrap().0 {
            assert!(
                cli.find_subcommand(step.cmd()).is_some(),
                "validate step {:?} hints `cargo xtask {}`, \
                 which is not a real subcommand",
                step.name(),
                step.cmd(),
            );
        }
    }

    #[test]
    fn keybred_uses_the_standard_gate_order() {
        let (steps, _) = steps(true, &[]).unwrap();
        let commands: Vec<_> = steps.iter().map(Step::cmd).collect();
        assert_eq!(
            &commands[..9],
            [
                "dep-age-check",
                "fmt",
                "canon-check",
                "records-check",
                "scripts-check",
                "dupes",
                "clippy",
                "doc",
                "deny",
            ]
        );
        assert_eq!(
            &commands[commands.len() - 3..],
            ["test", "coverage", "audit"]
        );
        assert_eq!(
            commands.len(),
            if cfg!(feature = "frontend") { 16 } else { 12 }
        );
    }

    #[test]
    fn frontend_steps_follow_the_feature_and_sit_after_deny() {
        // The frontend gates are in the list exactly when the
        // feature compiles them in, so the `[N/M]` total counts
        // only gates that exist.
        let all = steps(false, &[]).unwrap().0;
        let names: Vec<&str> = all.iter().map(Step::name).collect();
        let deny = names.iter().position(|n| *n == step::names::DENY).unwrap();
        let first = names.iter().position(|n| n.starts_with("Frontend"));
        if cfg!(feature = "frontend") {
            assert_eq!(first, Some(deny + 1), "{names:?}");
        } else {
            assert_eq!(first, None, "{names:?}");
        }
    }

    #[test]
    fn skipping_coverage_runs_the_workspace_tests_once() {
        let (steps, skipped) = steps(true, &["coverage".into()]).unwrap();
        assert_eq!(skipped, [step::names::COVERAGE]);
        let tests: Vec<_> = steps
            .iter()
            .filter(|s| s.cmd() == "test")
            .map(Step::name)
            .collect();
        assert_eq!(tests, ["Test (workspace)"]);
    }
}
