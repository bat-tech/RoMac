use crate::models::{AppConfig, LaunchTarget, PresenceInfo, PresenceType};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct ManagedSession {
    pub target: LaunchTarget,
    pub launched_at: Instant,
    pub has_been_in_game: bool,
    pub disconnect_strikes: u32,
    pub last_relaunch_at: Option<Instant>,
    pub relaunch_count: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelaunchReason {
    ProcessExited,
    Disconnected,
}

impl RelaunchReason {
    pub fn label(&self) -> &'static str {
        match self {
            Self::ProcessExited => "Process exited / crashed",
            Self::Disconnected => "Disconnected from game",
        }
    }
}

#[derive(Debug, Clone)]
pub struct RelaunchAction {
    pub account_id: String,
    pub target: LaunchTarget,
    pub reason: RelaunchReason,
    pub kill_existing_first: bool,
}

#[derive(Debug, Default)]
pub struct RelaunchTracker {
    sessions: HashMap<String, ManagedSession>,
}

impl RelaunchTracker {
    pub fn register_launch(&mut self, account_id: String, target: LaunchTarget, now: Instant) {
        self.sessions.insert(
            account_id,
            ManagedSession {
                target,
                launched_at: now,
                has_been_in_game: false,
                disconnect_strikes: 0,
                last_relaunch_at: None,
                relaunch_count: 0,
            },
        );
    }

    pub fn mark_relaunched(&mut self, account_id: &str, now: Instant) {
        if let Some(session) = self.sessions.get_mut(account_id) {
            session.launched_at = now;
            session.has_been_in_game = false;
            session.disconnect_strikes = 0;
            session.last_relaunch_at = Some(now);
            session.relaunch_count += 1;
        }
    }

    pub fn clear_account(&mut self, account_id: &str) {
        self.sessions.remove(account_id);
    }

    pub fn clear_all(&mut self) {
        self.sessions.clear();
    }

    pub fn evaluate(
        &mut self,
        config: &AppConfig,
        enabled_accounts: &HashSet<String>,
        running_accounts: &HashSet<String>,
        presences: &HashMap<String, PresenceInfo>,
        now: Instant,
    ) -> Vec<RelaunchAction> {
        if !config.auto_relaunch_enabled {
            return Vec::new();
        }

        let grace = Duration::from_secs(config.relaunch_grace_secs);
        let cooldown = Duration::from_secs(config.relaunch_cooldown_secs);
        let strike_limit = config.relaunch_disconnect_strikes.max(1);
        let mut actions = Vec::new();

        for (account_id, session) in &mut self.sessions {
            if !enabled_accounts.contains(account_id) {
                continue;
            }
            if now.duration_since(session.launched_at) < grace {
                continue;
            }
            if let Some(last) = session.last_relaunch_at {
                if now.duration_since(last) < cooldown {
                    continue;
                }
            }

            let is_running = running_accounts.contains(account_id);
            if !is_running {
                actions.push(RelaunchAction {
                    account_id: account_id.clone(),
                    target: session.target.clone(),
                    reason: RelaunchReason::ProcessExited,
                    kill_existing_first: false,
                });
                continue;
            }

            if let Some(presence) = presences.get(account_id) {
                match presence.presence_type {
                    PresenceType::InGame => {
                        session.has_been_in_game = true;
                        session.disconnect_strikes = 0;
                    }
                    PresenceType::Offline | PresenceType::Online | PresenceType::InStudio => {
                        if session.has_been_in_game {
                            session.disconnect_strikes += 1;
                            if session.disconnect_strikes >= strike_limit {
                                actions.push(RelaunchAction {
                                    account_id: account_id.clone(),
                                    target: session.target.clone(),
                                    reason: RelaunchReason::Disconnected,
                                    kill_existing_first: true,
                                });
                            }
                        }
                    }
                    PresenceType::Unknown => {}
                }
            }
        }

        actions
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_config() -> AppConfig {
        AppConfig {
            auto_relaunch_enabled: true,
            relaunch_grace_secs: 30,
            relaunch_disconnect_strikes: 2,
            relaunch_cooldown_secs: 20,
            ..Default::default()
        }
    }

    #[test]
    fn respects_grace_period_and_detects_process_exit() {
        let mut tracker = RelaunchTracker::default();
        let cfg = test_config();
        let start = Instant::now();
        tracker.register_launch(
            "100".into(),
            LaunchTarget::Place { place_id: 1818 },
            start,
        );

        let enabled = HashSet::from(["100".to_string()]);
        let running = HashSet::new();
        let presences = HashMap::new();

        // Within grace period -> no action
        let early = tracker.evaluate(
            &cfg,
            &enabled,
            &running,
            &presences,
            start + Duration::from_secs(10),
        );
        assert!(early.is_empty());

        // After grace period & process exited -> relaunch
        let after = tracker.evaluate(
            &cfg,
            &enabled,
            &running,
            &presences,
            start + Duration::from_secs(35),
        );
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].reason, RelaunchReason::ProcessExited);
        assert!(!after[0].kill_existing_first);
    }

    #[test]
    fn disconnect_strikes_accumulate_reset_and_respect_cooldown() {
        let mut tracker = RelaunchTracker::default();
        let cfg = test_config();
        let t0 = Instant::now();
        tracker.register_launch(
            "100".into(),
            LaunchTarget::Place { place_id: 1818 },
            t0,
        );

        let enabled = HashSet::from(["100".to_string()]);
        let running = HashSet::from(["100".to_string()]);

        // Observed InGame
        let mut presences = HashMap::new();
        presences.insert(
            "100".to_string(),
            PresenceInfo {
                presence_type: PresenceType::InGame,
                ..Default::default()
            },
        );
        assert!(tracker
            .evaluate(&cfg, &enabled, &running, &presences, t0 + Duration::from_secs(35))
            .is_empty());

        // Strike 1 (Online instead of InGame)
        presences.insert(
            "100".to_string(),
            PresenceInfo {
                presence_type: PresenceType::Online,
                ..Default::default()
            },
        );
        assert!(tracker
            .evaluate(&cfg, &enabled, &running, &presences, t0 + Duration::from_secs(40))
            .is_empty());

        // Back to InGame -> resets strikes
        presences.insert(
            "100".to_string(),
            PresenceInfo {
                presence_type: PresenceType::InGame,
                ..Default::default()
            },
        );
        assert!(tracker
            .evaluate(&cfg, &enabled, &running, &presences, t0 + Duration::from_secs(45))
            .is_empty());

        // Two consecutive offline/online checks trigger disconnect relaunch
        presences.insert(
            "100".to_string(),
            PresenceInfo {
                presence_type: PresenceType::Offline,
                ..Default::default()
            },
        );
        assert!(tracker
            .evaluate(&cfg, &enabled, &running, &presences, t0 + Duration::from_secs(50))
            .is_empty());
        let acts = tracker.evaluate(&cfg, &enabled, &running, &presences, t0 + Duration::from_secs(55));
        assert_eq!(acts.len(), 1);
        assert_eq!(acts[0].reason, RelaunchReason::Disconnected);
        assert!(acts[0].kill_existing_first);

        // Cooldown throttling after mark_relaunched
        let t_relaunch = t0 + Duration::from_secs(55);
        tracker.mark_relaunched("100", t_relaunch);
        let during_grace = tracker.evaluate(
            &cfg,
            &enabled,
            &HashSet::new(),
            &presences,
            t_relaunch + Duration::from_secs(10),
        );
        assert!(during_grace.is_empty());
    }
}
