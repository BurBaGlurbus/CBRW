//! Repeated work on the clock that the caller passes in, so that tests can run hours of a
//! session in a moment.

/// Something the original repeats with `InvokeRepeating` or a loop that waits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Repeat {
    period: f64,
    due: f64,
}

impl Repeat {
    /// Runs for the first time one period after `now`.
    pub fn after(now: f64, period: f64) -> Self {
        Self {
            period,
            due: now + period,
        }
    }

    /// Runs for the first time at the next question.
    pub fn at_once(period: f64) -> Self {
        Self {
            period,
            due: f64::NEG_INFINITY,
        }
    }

    /// Whether it runs now. The full period passes after each run, however late the run was,
    /// so it is never faster than its rate. Hosts with a flood protection rely on that.
    pub fn is_due(&mut self, now: f64) -> bool {
        let run = now >= self.due;
        if run {
            self.due = now + self.period;
        }
        run
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_run_does_not_bring_the_next_one_closer() {
        let mut repeat = Repeat::after(10.0, 1.0);
        assert!(!repeat.is_due(10.9));
        assert!(repeat.is_due(11.5));
        assert!(!repeat.is_due(12.4));
        assert!(repeat.is_due(12.5));
        assert!(Repeat::at_once(1.0).is_due(0.0));
    }
}
