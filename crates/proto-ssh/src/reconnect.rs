//! Exponential-backoff reconnection state machine driven by [`ReconnectPolicy`].

use std::time::Duration;

use rustremote_core::settings::ReconnectPolicy;

/// Tracks retry attempts and computes bounded exponential backoff delays.
#[derive(Debug, Clone)]
pub struct ReconnectState {
    policy: ReconnectPolicy,
    attempts: u32,
}

impl ReconnectState {
    /// Create a new reconnect tracker for `policy`.
    pub fn new(policy: ReconnectPolicy) -> Self {
        Self {
            policy,
            attempts: 0,
        }
    }

    /// Number of retry delays issued so far since the last [`Self::reset`].
    pub fn attempts(&self) -> u32 {
        self.attempts
    }

    /// Reset retry counter after a successful reconnection.
    pub fn reset(&mut self) {
        self.attempts = 0;
    }

    /// Compute the next backoff delay, or `None` if disabled or exhausted.
    pub fn next_delay(&mut self) -> Option<Duration> {
        if !self.policy.enabled || self.attempts >= self.policy.max_attempts {
            return None;
        }

        let multiplier = 1u32.checked_shl(self.attempts).unwrap_or(u32::MAX);
        let raw_ms = self.policy.initial_delay_ms.saturating_mul(multiplier);
        let delay_ms = raw_ms.min(self.policy.max_delay_ms);
        self.attempts = self.attempts.saturating_add(1);
        Some(Duration::from_millis(u64::from(delay_ms)))
    }
}

#[cfg(test)]
mod tests {
    use super::ReconnectState;
    use rustremote_core::settings::ReconnectPolicy;
    use std::time::Duration;

    #[test]
    fn disabled_policy_never_retries() {
        let mut state = ReconnectState::new(ReconnectPolicy {
            enabled: false,
            max_attempts: 5,
            initial_delay_ms: 500,
            max_delay_ms: 5000,
        });
        assert_eq!(state.next_delay(), None);
        assert_eq!(state.attempts(), 0);
    }

    #[test]
    fn exponential_backoff_caps_stops_and_resets() {
        let mut state = ReconnectState::new(ReconnectPolicy {
            enabled: true,
            max_attempts: 4,
            initial_delay_ms: 1000,
            max_delay_ms: 3000,
        });
        assert_eq!(state.next_delay(), Some(Duration::from_millis(1000)));
        assert_eq!(state.next_delay(), Some(Duration::from_millis(2000)));
        assert_eq!(state.next_delay(), Some(Duration::from_millis(3000)));
        assert_eq!(state.next_delay(), Some(Duration::from_millis(3000)));
        assert_eq!(state.next_delay(), None);
        assert_eq!(state.attempts(), 4);

        state.reset();
        assert_eq!(state.attempts(), 0);
        assert_eq!(state.next_delay(), Some(Duration::from_millis(1000)));
    }

    #[test]
    fn large_attempt_count_does_not_overflow() {
        let mut state = ReconnectState::new(ReconnectPolicy {
            enabled: true,
            max_attempts: 100,
            initial_delay_ms: 100,
            max_delay_ms: 5000,
        });
        for _ in 0..100 {
            let delay = state.next_delay().expect("delay present");
            assert!(delay <= Duration::from_millis(5000));
        }
        assert_eq!(state.next_delay(), None);
    }
}
