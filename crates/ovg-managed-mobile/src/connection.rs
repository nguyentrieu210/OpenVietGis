//! Provider-neutral managed connection and foreground sync scheduling policy.
//! This is not an authority or transport implementation. The native host
//! supplies trusted monotonic time and records only validated observations.

use serde::{Deserialize, Serialize};

const ONLINE_FRESH_MS: u64 = 30_000;
const IDLE_MS: u64 = 15_000;
const WORK_MS: u64 = 500;
const MAX_FAILURES: u8 = 6;
const MAX_RETRY_MS: u64 = 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkState {
    Unverified,
    Online,
    Reconnecting,
    Offline,
    ServerUnavailable,
    ProtocolError,
    ManualOffline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncMode {
    Manual,
    ReadOnly,
    Upload,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncHold {
    RetryExhausted,
    ReviewRequired,
    LocalError,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectionStatus {
    pub link: LinkState,
    pub mode: SyncMode,
    pub manual_offline: bool,
    pub hold: Option<SyncHold>,
    pub failures: u8,
    pub next_tick_in_ms: Option<u64>,
    pub last_verified_age_ms: Option<u64>,
    pub lease_remaining_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TickResult {
    Progress,
    Idle,
    Retry,
    Review,
    LocalError,
}

/// State is deliberately session-local. New authenticated sessions start
/// Manual, Unverified; neither consent nor a prior server observation survives
/// reauthentication or an identity-provider change.
pub struct ConnectionController {
    link: LinkState,
    mode: SyncMode,
    manual_offline: bool,
    verified_at: Option<u64>,
    failures: u8,
    next_due: u64,
    hold: Option<SyncHold>,
    seed: u64,
}

impl ConnectionController {
    pub fn new(seed: u64) -> Self {
        Self {
            link: LinkState::Unverified,
            mode: SyncMode::Manual,
            manual_offline: false,
            verified_at: None,
            failures: 0,
            next_due: 0,
            hold: None,
            seed,
        }
    }

    pub fn manual_offline(&self) -> bool {
        self.manual_offline
    }

    pub fn set_offline(&mut self, offline: bool, now: u64) {
        if self.manual_offline == offline {
            return;
        }
        self.manual_offline = offline;
        if offline {
            self.mode = SyncMode::Manual;
        }
        self.link = if offline {
            LinkState::ManualOffline
        } else {
            LinkState::Unverified
        };
        self.verified_at = None;
        // Going online must not clear a review hold or restore upload consent.
        self.next_due = now;
    }

    pub fn configure(&mut self, mode: SyncMode, now: u64) {
        self.mode = if self.manual_offline {
            SyncMode::Manual
        } else {
            mode
        };
        self.failures = 0;
        self.hold = None;
        self.next_due = now;
    }

    pub fn checking(&mut self, now: u64) {
        if !self.manual_offline && self.effective_link(now) != LinkState::Online {
            self.link = LinkState::Reconnecting;
        }
    }

    /// Only call after validating the exact live session, scope and epoch.
    pub fn verified(&mut self, now: u64) {
        if !self.manual_offline {
            self.link = LinkState::Online;
            self.verified_at = Some(now);
        }
    }

    pub fn observe_failure(&mut self, state: LinkState) {
        debug_assert!(matches!(
            state,
            LinkState::Offline | LinkState::ServerUnavailable | LinkState::ProtocolError
        ));
        if !self.manual_offline {
            self.link = state;
        }
    }

    fn effective_link(&self, now: u64) -> LinkState {
        if self.manual_offline {
            return LinkState::ManualOffline;
        }
        if self.link == LinkState::Online
            && self
                .verified_at
                .and_then(|t| now.checked_sub(t))
                .is_none_or(|age| age >= ONLINE_FRESH_MS)
        {
            return LinkState::Unverified;
        }
        self.link
    }

    pub fn status(&self, now: u64, lease_remaining_ms: u64) -> ConnectionStatus {
        let scheduled =
            self.mode != SyncMode::Manual && !self.manual_offline && self.hold.is_none();
        ConnectionStatus {
            link: self.effective_link(now),
            mode: self.mode,
            manual_offline: self.manual_offline,
            hold: self.hold,
            failures: self.failures,
            next_tick_in_ms: scheduled.then(|| self.next_due.saturating_sub(now)),
            last_verified_age_ms: self.verified_at.and_then(|t| now.checked_sub(t)),
            lease_remaining_ms,
        }
    }

    /// No timer or network call here. A serialized host tick must obtain
    /// authority afresh and execute at most one bounded existing sync step.
    pub fn due(&self, now: u64) -> Option<bool> {
        if self.manual_offline || self.hold.is_some() || now < self.next_due {
            return None;
        }
        match self.mode {
            SyncMode::Manual => None,
            SyncMode::ReadOnly => Some(false),
            SyncMode::Upload => Some(true),
        }
    }

    pub fn finish_tick(&mut self, now: u64, result: TickResult) {
        match result {
            TickResult::Progress | TickResult::Idle => {
                self.failures = 0;
                self.next_due = now.saturating_add(if result == TickResult::Progress {
                    WORK_MS
                } else {
                    IDLE_MS
                });
            }
            TickResult::Retry => {
                self.failures = self.failures.saturating_add(1);
                if self.failures >= MAX_FAILURES {
                    self.hold = Some(SyncHold::RetryExhausted);
                    return;
                }
                let base = (1_000u64 << (self.failures - 1)).min(MAX_RETRY_MS);
                // Stable per-session jitter without a dependency or clock input
                // from the renderer. No retry is faster than the base interval.
                let jitter = self.seed.rotate_left(u32::from(self.failures) * 7) % (base / 4 + 1);
                self.next_due = now.saturating_add((base + jitter).min(MAX_RETRY_MS));
            }
            TickResult::Review => self.hold = Some(SyncHold::ReviewRequired),
            TickResult::LocalError => self.hold = Some(SyncHold::LocalError),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_authority_not_network_hint_certifies_online() {
        let mut c = ConnectionController::new(17);
        assert_eq!(c.status(100, 900).link, LinkState::Unverified);
        c.checking(100);
        assert_eq!(c.status(100, 900).link, LinkState::Reconnecting);
        c.verified(100);
        assert_eq!(c.status(101, 899).link, LinkState::Online);
        assert_eq!(c.status(30_100, 899).link, LinkState::Unverified);
        c.observe_failure(LinkState::ServerUnavailable);
        assert_eq!(c.status(30_101, 899).link, LinkState::ServerUnavailable);
        c.set_offline(true, 30_102);
        c.verified(30_103);
        assert_eq!(c.status(30_103, 899).link, LinkState::ManualOffline);
        c.set_offline(false, 30_104);
        assert_eq!(c.status(30_104, 899).link, LinkState::Unverified);
        assert_eq!(c.status(30_104, 899).last_verified_age_ms, None);
    }

    #[test]
    fn explicit_consent_bounded_retry_and_holds() {
        let mut c = ConnectionController::new(15);
        assert_eq!(c.due(0), None);
        c.configure(SyncMode::ReadOnly, 10);
        assert_eq!(c.due(10), Some(false));
        let mut now = 10;
        for failure in 1..MAX_FAILURES {
            c.finish_tick(now, TickResult::Retry);
            let delay = c.status(now, 100_000).next_tick_in_ms.unwrap();
            let base = 1_000u64 << (failure - 1);
            assert!((base..=base + base / 4).contains(&delay));
            assert_eq!(c.due(now + delay - 1), None);
            now += delay;
            assert_eq!(c.due(now), Some(false));
        }
        c.finish_tick(now, TickResult::Retry);
        assert_eq!(c.status(now, 100).hold, Some(SyncHold::RetryExhausted));
        assert_eq!(c.due(u64::MAX), None);
        c.set_offline(true, now);
        c.set_offline(false, now);
        assert_eq!(c.due(now), None, "offline toggle cannot clear hold");
        c.configure(SyncMode::Upload, now);
        assert_eq!(c.due(now), Some(true));
        c.finish_tick(now, TickResult::Review);
        assert_eq!(c.due(u64::MAX), None);
        c.configure(SyncMode::Manual, now);
        assert_eq!(c.due(u64::MAX), None);
    }
}
