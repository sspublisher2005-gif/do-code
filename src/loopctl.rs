//! Mission loop controller — the `while tool_use` engine.
//!
//! Wraps every mission step in one bounded loop policy: a maximum step
//! count, wall-clock budget, and repeat-failure (stall) detection. The
//! controller is a pure decision engine; the workflow consults it at safe
//! boundaries (between steps, never mid-tool-call) so a pause never
//! destroys in-flight work or evidence.

use crate::error::{DocodeError, Result};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Loop policy values; overridable from `[loop]` in docode.config.toml.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LoopPolicy {
    /// Hard ceiling on model/step iterations per mission run.
    pub max_steps: usize,
    /// Same-failure repetitions before the loop declares a stall.
    pub stall_limit: usize,
    /// Wall-clock ceiling for one mission run, in minutes.
    pub max_wall_minutes: u64,
}

impl Default for LoopPolicy {
    fn default() -> Self {
        Self {
            max_steps: 40,
            stall_limit: 3,
            max_wall_minutes: 30,
        }
    }
}

impl LoopPolicy {
    /// Budget for a task the classifier called Complex: double the step and
    /// wall-clock ceilings. Never below the configured values, so a
    /// misclassified hard task cannot die sooner than it does today. Policy,
    /// not measurement: no fixture yet shows a task that needs the extra room.
    pub fn scaled_for(&self, complexity: crate::dispatch::TaskComplexity) -> Self {
        let factor: usize = match complexity {
            crate::dispatch::TaskComplexity::Simple | crate::dispatch::TaskComplexity::Standard => {
                1
            }
            crate::dispatch::TaskComplexity::Complex => 2,
        };
        Self {
            max_steps: self.max_steps.saturating_mul(factor),
            stall_limit: self.stall_limit,
            max_wall_minutes: self.max_wall_minutes.saturating_mul(factor as u64),
        }
    }
}

/// What the workflow must do next at a safe boundary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoopDecision {
    /// Keep going.
    Continue,
    /// Finish the current work, persist, and stop before starting new work.
    Pause(String),
}

/// Mutable loop state for one mission run.
#[derive(Clone, Debug)]
pub struct LoopState {
    policy: LoopPolicy,
    steps_taken: usize,
    consecutive_failures: usize,
    last_failure: Option<String>,
    started_at: std::time::Instant,
}

impl LoopState {
    pub fn new(policy: LoopPolicy) -> Self {
        Self {
            policy,
            steps_taken: 0,
            consecutive_failures: 0,
            last_failure: None,
            started_at: std::time::Instant::now(),
        }
    }

    /// Consult at a safe boundary before starting a new step.
    pub fn begin_step(&self) -> Result<LoopDecision> {
        if self.steps_taken >= self.policy.max_steps {
            return Ok(LoopDecision::Pause(format!(
                "step budget reached ({} steps); mission paused at a safe boundary",
                self.policy.max_steps
            )));
        }
        let elapsed = Duration::from_secs(self.started_at.elapsed().as_secs());
        if elapsed >= Duration::from_secs(self.policy.max_wall_minutes * 60) {
            return Ok(LoopDecision::Pause(format!(
                "wall-clock budget reached ({} minutes); mission paused at a safe boundary",
                self.policy.max_wall_minutes
            )));
        }
        if self.consecutive_failures >= self.policy.stall_limit {
            return Ok(LoopDecision::Pause(format!(
                "stall detected: the same failure repeated {} times ({:?}); mission paused",
                self.consecutive_failures, self.last_failure
            )));
        }
        Ok(LoopDecision::Continue)
    }

    pub fn record_success(&mut self) {
        self.steps_taken = self.steps_taken.saturating_add(1);
        self.consecutive_failures = 0;
        self.last_failure = None;
    }

    /// Record a failure; `fingerprint` should identify the *kind* of failure
    /// (stable across retries of the same underlying problem).
    pub fn record_failure(&mut self, fingerprint: &str) {
        self.steps_taken = self.steps_taken.saturating_add(1);
        if self.last_failure.as_deref() == Some(fingerprint) {
            self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        } else {
            self.consecutive_failures = 1;
            self.last_failure = Some(fingerprint.to_string());
        }
    }

    /// Stable fingerprint for a workflow error, used by stall detection.
    pub fn fingerprint(error: &DocodeError) -> String {
        match error {
            DocodeError::Message(m) => format!("message:{m}"),
            DocodeError::Io { path, .. } => format!("io:{}", path.display()),
            DocodeError::Config(m) => format!("config:{m}"),
            DocodeError::Safety(m) => format!("safety:{m}"),
            DocodeError::Provider(m) => format!("provider:{m}"),
        }
    }
}

/// Persisted loop summary stored with the mission so resume can show why a
/// run paused and stall detection survives process restarts.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct LoopSummary {
    pub steps_taken: usize,
    pub paused_reason: Option<String>,
    #[serde(default)]
    pub consecutive_failures: usize,
    #[serde(default)]
    pub last_failure: Option<String>,
}

/// Per-mission loop state persistence (`.docode/missions/<id>/loopstate.json`).
pub fn load_summary(mission_dir: &std::path::Path) -> Result<Option<LoopSummary>> {
    let path = mission_dir.join("loopstate.json");
    if !path.exists() {
        return Ok(None);
    }
    let bytes = crate::storage::read_bounded_regular(&path, 64 * 1024)?;
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|e| DocodeError::Message(format!("corrupt loop state: {e}")))
}

pub fn save_summary(mission_dir: &std::path::Path, summary: &LoopSummary) -> Result<()> {
    crate::storage::ensure_private_dir(mission_dir)?;
    let bytes =
        serde_json::to_vec_pretty(summary).map_err(|e| DocodeError::Message(e.to_string()))?;
    crate::storage::write_atomic(&mission_dir.join("loopstate.json"), &bytes, true)
}

impl LoopState {
    /// Seed a new run from a persisted summary (resume-aware budgets).
    pub fn resumed(policy: LoopPolicy, summary: &LoopSummary) -> Self {
        Self {
            policy,
            steps_taken: summary.steps_taken,
            consecutive_failures: summary.consecutive_failures,
            last_failure: summary.last_failure.clone(),
            started_at: std::time::Instant::now(),
        }
    }

    pub fn summary(&self, paused_reason: Option<String>) -> LoopSummary {
        LoopSummary {
            steps_taken: self.steps_taken,
            paused_reason,
            consecutive_failures: self.consecutive_failures,
            last_failure: self.last_failure.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy() -> LoopPolicy {
        LoopPolicy {
            max_steps: 3,
            stall_limit: 2,
            max_wall_minutes: 30,
        }
    }

    #[test]
    fn budgets_scale_up_for_complex_tasks_only() {
        use crate::dispatch::TaskComplexity;
        let base = LoopPolicy::default();
        for simple in [TaskComplexity::Simple, TaskComplexity::Standard] {
            let scaled = base.scaled_for(simple);
            assert_eq!(scaled.max_steps, base.max_steps);
            assert_eq!(scaled.max_wall_minutes, base.max_wall_minutes);
            assert_eq!(scaled.stall_limit, base.stall_limit);
        }
        let scaled = base.scaled_for(TaskComplexity::Complex);
        assert_eq!(scaled.max_steps, base.max_steps * 2);
        assert_eq!(scaled.max_wall_minutes, base.max_wall_minutes * 2);
        assert_eq!(scaled.stall_limit, base.stall_limit);
        // The floor is the configured value, whatever the operator set.
        let tight = LoopPolicy {
            max_steps: 5,
            stall_limit: 1,
            max_wall_minutes: 2,
        };
        assert!(tight.scaled_for(TaskComplexity::Complex).max_steps >= tight.max_steps);
        assert!(
            tight.scaled_for(TaskComplexity::Complex).max_wall_minutes >= tight.max_wall_minutes
        );
    }

    #[test]
    fn pauses_at_step_budget() {
        let mut state = LoopState::new(policy());
        for _ in 0..3 {
            state.record_success();
        }
        assert_eq!(
            state.begin_step().unwrap(),
            LoopDecision::Pause(
                "step budget reached (3 steps); mission paused at a safe boundary".into()
            )
        );
    }

    #[test]
    fn continues_within_budget() {
        let mut state = LoopState::new(policy());
        state.record_success();
        state.record_success();
        assert_eq!(state.begin_step().unwrap(), LoopDecision::Continue);
    }

    #[test]
    fn detects_stall_after_repeated_identical_failures() {
        // High step budget so the stall limit (not the step count) fires.
        let mut state = LoopState::new(LoopPolicy {
            max_steps: 20,
            stall_limit: 2,
            max_wall_minutes: 30,
        });
        state.record_failure("provider:rate limited");
        state.record_failure("provider:rate limited");
        assert!(matches!(
            state.begin_step().unwrap(),
            LoopDecision::Pause(_)
        ));
    }

    #[test]
    fn resets_failure_streak_on_success() {
        let mut state = LoopState::new(LoopPolicy {
            max_steps: 20,
            stall_limit: 2,
            max_wall_minutes: 30,
        });
        state.record_failure("provider:rate limited");
        state.record_success();
        state.record_failure("provider:rate limited");
        assert_eq!(state.begin_step().unwrap(), LoopDecision::Continue);
    }

    #[test]
    fn distinct_failures_do_not_stall() {
        let mut state = LoopState::new(LoopPolicy {
            max_steps: 20,
            stall_limit: 2,
            max_wall_minutes: 30,
        });
        state.record_failure("provider:a");
        state.record_failure("provider:b");
        state.record_failure("provider:c");
        assert_eq!(state.begin_step().unwrap(), LoopDecision::Continue);
    }

    #[test]
    fn fingerprints_are_stable_per_error_kind() {
        let a = LoopState::fingerprint(&DocodeError::Safety("x".into()));
        let b = LoopState::fingerprint(&DocodeError::Safety("x".into()));
        assert_eq!(a, b);
        let c = LoopState::fingerprint(&DocodeError::Provider("x".into()));
        assert_ne!(a, c);
    }
}
