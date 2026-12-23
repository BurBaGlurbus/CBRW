//! Keeps a single player from flooding the host.

/// How much a member may send. A packet costs one, and one more for every [`BYTES`].
pub(crate) struct Budget {
    left: f64,
    /// When the last packet was paid.
    at: f64,
}

/// Enough for everything that has waited while a connection was gone.
const MOST: f64 = 300.0;
const PER_SECOND: f64 = 100.0;
const BYTES: f64 = 512.0;

impl Default for Budget {
    fn default() -> Self {
        Self {
            left: MOST,
            at: 0.0,
        }
    }
}

impl Budget {
    /// Returns `false` if there is not enough left for another packet.
    pub fn pay(&mut self, now: f64, bytes: usize) -> bool {
        self.left = (self.left + PER_SECOND * (now - self.at)).min(MOST);
        self.at = now;
        let price = 1.0 + bytes as f64 / BYTES;
        let enough = self.left >= price;
        if enough {
            self.left -= price;
        }
        enough
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_flood_empties_the_budget() {
        let mut budget = Budget::default();
        // Twenty packets in every second, for ten minutes.
        for number in 0..12_000 {
            assert!(budget.pay(f64::from(number) / 20.0, 40));
        }
        let paid = (0..2000).filter(|_| budget.pay(600.0, 40)).count();
        assert!((250..=300).contains(&paid), "{paid}");
        assert!(!budget.pay(600.0, 40));
        assert!(budget.pay(601.0, 40));
    }
}
