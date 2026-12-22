//! Curves as Unity stores them (`AnimationCurve`).

/// Time, value and slope of a key.
pub type Key = (f32, f32, f32);

/// The value of a curve at a time: a cubic Hermite piece between two keys, and the outermost
/// values before the first and after the last one.
pub fn value_at(keys: &[Key], time: f32) -> f32 {
    for pair in keys.windows(2) {
        let [(start, from, leaves), (end, to, arrives)] = [pair[0], pair[1]];
        if time <= end {
            let x = ((time - start) / (end - start)).max(0.0);
            return from
                + (to - from) * x * x * (3.0 - 2.0 * x)
                + (end - start) * x * (1.0 - x) * (leaves * (1.0 - x) - arrives * x);
        }
    }
    keys.last().map_or(0.0, |&(_, value, _)| value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_curve_meets_its_keys_and_their_slopes() {
        let keys = [(0.1, 1.0, -10.0), (0.2, 0.5, -2.5), (1.0, 0.0, -0.1)];
        for (time, value, _) in keys {
            assert!((value_at(&keys, time) - value).abs() < 1e-6);
        }
        assert_eq!(value_at(&keys, 0.0), 1.0);
        assert_eq!(value_at(&keys, 3.0), 0.0);
        let slope = (value_at(&keys, 0.2) - value_at(&keys, 0.199)) / 0.001;
        assert!((slope + 2.5).abs() < 0.1, "{slope}");
        assert_eq!(value_at(&[], 0.5), 0.0);
    }
}
