//! Healer: brain Action -> repair plan. DRY-RUN BY DEFAULT.
//!
//! Design lifted from the Google AI Mode "MORE" healer.rs copy
//! box relayed 2026-12-21 (execute_self_repair mapping failed
//! checks to Linux repair commands via Command). Lifted safer:
//! a plan is plain argv steps, never a shell string, and
//! NOTHING executes -- in particular no pkill, no systemctl --
//! unless the caller passes an explicit execute policy.
//! Destructive steps (restart/kill) need a second explicit
//! allow. Dry-run and blocked steps report as exactly that,
//! never as success. No Clippy.

use crate::Action;
use std::process::Command;

#[derive(Clone, Debug, PartialEq)]
pub struct RepairStep {
    pub program: String,
    pub args: Vec<String>,
    pub description: String,
    /// Restart/kill-class step: needs allow_destructive too.
    pub destructive: bool,
}

impl RepairStep {
    fn new(program: &str, args: &[&str], description: &str, destructive: bool) -> Self {
        RepairStep {
            program: program.to_string(),
            args: args.iter().map(|s| s.to_string()).collect(),
            description: description.to_string(),
            destructive,
        }
    }
    pub fn argv_line(&self) -> String {
        let mut s = self.program.clone();
        for a in &self.args {
            s.push(' ');
            s.push_str(a);
        }
        s
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RepairPlan {
    pub action: Action,
    pub subsystem: &'static str,
    pub steps: Vec<RepairStep>,
}

/// Execution policy. Default = dry-run, nothing runs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RepairPolicy {
    pub execute: bool,
    pub allow_destructive: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StepOutcome {
    DryRun,
    BlockedDestructive,
    Rejected(String),
    Ran { success: bool, status: String },
}

#[derive(Clone, Debug)]
pub struct RepairReport {
    pub plan: RepairPlan,
    pub outcomes: Vec<StepOutcome>,
}

impl RepairReport {
    pub fn executed_any(&self) -> bool {
        self.outcomes.iter().any(|o| matches!(o, StepOutcome::Ran { .. }))
    }
}

/// Programs a repair plan may ever name. Anything else is
/// rejected at execution time, even with execute=true.
const ALLOWLIST: &[&str] = &[
    "systemctl", "pactl", "wpctl", "pkill", "test", "ls", "cat",
    "rustytree-pod", "rustytree-avgpu", "true", "false", "touch",
];

fn argv_is_safe(step: &RepairStep) -> Result<(), String> {
    if !ALLOWLIST.contains(&step.program.as_str()) {
        return Err(format!("program not allowlisted: {}", step.program));
    }
    for a in std::iter::once(&step.program).chain(step.args.iter()) {
        if a.chars().any(|c| matches!(c, ';' | '|' | '&' | '$' | '`' | '<' | '>' | '\n')) {
            return Err(format!("shell metacharacter in argv: {a}"));
        }
    }
    Ok(())
}

/// Map a brain action to its repair plan. Idle/Complain/Sleep
/// plan no host commands (sleep = storage save, caller's job).
pub fn plan_for(action: Action) -> RepairPlan {
    let (subsystem, steps): (&'static str, Vec<RepairStep>) = match action {
        Action::PushGpu => (
            "gpu",
            vec![
                RepairStep::new("ls", &["/dev/dri"], "check DRM render nodes exist", false),
                RepairStep::new("systemctl", &["--user", "status", "rustytree-avgpu"], "avgpu service state", false),
                RepairStep::new("systemctl", &["--user", "restart", "rustytree-avgpu"], "restart avgpu host", true),
            ],
        ),
        Action::Heal => (
            "audio",
            vec![
                RepairStep::new("pactl", &["info"], "PipeWire/Pulse server reachable", false),
                RepairStep::new("systemctl", &["--user", "restart", "pipewire", "wireplumber"], "restart audio stack", true),
            ],
        ),
        Action::ProbeVsock => (
            "vsock",
            vec![
                RepairStep::new("ls", &["-l", "/dev/vhost-vsock", "/dev/kvm"], "vsock/kvm devices present", false),
                RepairStep::new("systemctl", &["--user", "status", "rustytree-pod"], "pod service state", false),
            ],
        ),
        Action::ShrinkMemory => (
            "memory",
            vec![RepairStep::new("rustytree-pod", &["balloon", "shrink"], "shrink guest balloon", true)],
        ),
        Action::Complain => (
            "session",
            vec![RepairStep::new("cat", &["/proc/meminfo"], "snapshot host memory for the log", false)],
        ),
        Action::Idle | Action::Sleep => ("none", Vec::new()),
    };
    RepairPlan { action, subsystem, steps }
}

/// Audio-specific plan (commands parser: "heal audio").
pub fn plan_heal_audio() -> RepairPlan {
    plan_for(Action::Heal)
}

/// Run a plan under policy. Default policy executes NOTHING.
pub fn run_plan(plan: RepairPlan, policy: RepairPolicy) -> RepairReport {
    let mut outcomes = Vec::with_capacity(plan.steps.len());
    for step in &plan.steps {
        if let Err(why) = argv_is_safe(step) {
            outcomes.push(StepOutcome::Rejected(why));
            continue;
        }
        if !policy.execute {
            outcomes.push(StepOutcome::DryRun);
            continue;
        }
        if step.destructive && !policy.allow_destructive {
            outcomes.push(StepOutcome::BlockedDestructive);
            continue;
        }
        match Command::new(&step.program).args(&step.args).output() {
            Ok(out) => outcomes.push(StepOutcome::Ran {
                success: out.status.success(),
                status: out.status.to_string(),
            }),
            Err(e) => outcomes.push(StepOutcome::Ran { success: false, status: format!("spawn: {e}") }),
        }
    }
    RepairReport { plan, outcomes }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dry_run_default_executes_nothing() {
        // A step that would leave evidence if it ran.
        let marker = std::env::temp_dir().join(format!("rt-norn-healer-marker-{}", std::process::id()));
        let _ = std::fs::remove_file(&marker);
        let plan = RepairPlan {
            action: Action::Heal,
            subsystem: "test",
            steps: vec![RepairStep::new("touch", &[marker.to_str().unwrap()], "marker", false)],
        };
        let report = run_plan(plan, RepairPolicy::default());
        assert_eq!(report.outcomes, vec![StepOutcome::DryRun]);
        assert!(!report.executed_any());
        assert!(!marker.exists(), "dry-run must not execute");
    }

    #[test]
    fn explicit_execute_runs_and_destructive_needs_second_allow() {
        let marker = std::env::temp_dir().join(format!("rt-norn-healer-marker2-{}", std::process::id()));
        let _ = std::fs::remove_file(&marker);
        let plan = RepairPlan {
            action: Action::Heal,
            subsystem: "test",
            steps: vec![
                RepairStep::new("touch", &[marker.to_str().unwrap()], "marker", false),
                RepairStep::new("pkill", &["-f", "rustytree-pod"], "kill pod", true),
            ],
        };
        // execute=true but destructive not allowed: touch runs,
        // pkill is blocked, never spawned.
        let report = run_plan(plan.clone(), RepairPolicy { execute: true, allow_destructive: false });
        assert!(matches!(report.outcomes[0], StepOutcome::Ran { success: true, .. }));
        assert_eq!(report.outcomes[1], StepOutcome::BlockedDestructive);
        assert!(marker.exists());
        let _ = std::fs::remove_file(&marker);
    }

    #[test]
    fn plans_map_actions_and_reject_shell() {
        assert_eq!(plan_for(Action::PushGpu).subsystem, "gpu");
        assert_eq!(plan_for(Action::Heal).subsystem, "audio");
        assert_eq!(plan_for(Action::ProbeVsock).subsystem, "vsock");
        assert!(plan_for(Action::Sleep).steps.is_empty());
        // Every planned step is allowlisted and shell-free, and
        // every systemctl/pkill step that mutates is destructive.
        for action in [Action::PushGpu, Action::Heal, Action::ProbeVsock, Action::ShrinkMemory, Action::Complain] {
            for step in &plan_for(action).steps {
                assert!(argv_is_safe(step).is_ok(), "unsafe planned step: {}", step.argv_line());
                if step.program == "pkill" || step.args.iter().any(|a| a == "restart") {
                    assert!(step.destructive, "mutating step must be destructive: {}", step.argv_line());
                }
            }
        }
        let evil = RepairPlan {
            action: Action::Heal,
            subsystem: "test",
            steps: vec![RepairStep::new("systemctl", &["restart", "x; rm -rf /"], "evil", true)],
        };
        let report = run_plan(evil, RepairPolicy { execute: true, allow_destructive: true });
        assert!(matches!(report.outcomes[0], StepOutcome::Rejected(_)));
        assert!(!report.executed_any());
    }
}
