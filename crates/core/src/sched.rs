//! Turn order, modelled on the kernel's Completely Fair Scheduler.
//!
//! Every actor has a virtual runtime. The actor with the lowest virtual
//! runtime acts next and is then charged for what it did; the charge is
//! scaled by a weight derived from its `nice` value, so a low-nice actor's
//! clock advances slowly and it gets more turns.

pub const NICE_MIN: i8 = -10;
pub const NICE_MAX: i8 = 10;

/// Weight for nice 0. A cost of `c` charged at this weight advances the
/// virtual clock by exactly `c`.
pub const NICE_0_WEIGHT: u64 = 1024;

/// `1024 * 1.08^(-nice)` for nice -10..=10. The kernel uses about 1.25 per
/// step, which is far too steep for a game: here the extremes are roughly
/// 2.2x and 0.46x normal speed.
const WEIGHTS: [u64; 21] = [
    2211, 2047, 1895, 1755, 1625, 1505, 1393, 1290, 1194, 1106, // -10..=-1
    1024, // 0
    948, 878, 813, 753, 697, 645, 597, 553, 512, 474, // 1..=10
];

pub fn weight(nice: i8) -> u64 {
    let n = nice.clamp(NICE_MIN, NICE_MAX);
    WEIGHTS[(i32::from(n) - i32::from(NICE_MIN)) as usize]
}

/// How far an actor's virtual clock advances for an action of `cost`.
pub fn charge(cost: u32, nice: i8) -> u64 {
    u64::from(cost) * NICE_0_WEIGHT / weight(nice)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nice_zero_is_charged_at_face_value() {
        assert_eq!(charge(100, 0), 100);
    }

    #[test]
    fn weights_fall_as_nice_rises() {
        for n in NICE_MIN..NICE_MAX {
            assert!(weight(n) > weight(n + 1));
            assert!(charge(100, n) < charge(100, n + 1));
        }
    }

    #[test]
    fn out_of_range_nice_is_clamped() {
        assert_eq!(weight(-128), weight(NICE_MIN));
        assert_eq!(weight(127), weight(NICE_MAX));
    }

    #[test]
    fn lower_nice_gets_more_turns() {
        // Simulate three actors for a fixed span of virtual time.
        let nices = [-5i8, 0, 5];
        let mut clocks = [0u64; 3];
        let mut turns = [0u32; 3];
        for _ in 0..3000 {
            let i = (0..3).min_by_key(|&i| (clocks[i], i)).unwrap();
            clocks[i] += charge(100, nices[i]);
            turns[i] += 1;
        }
        assert!(turns[0] > turns[1] && turns[1] > turns[2], "{turns:?}");
        // Shares track the weights to within a couple of percent.
        let expected = weight(-5) as f64 / weight(5) as f64;
        let actual = f64::from(turns[0]) / f64::from(turns[2]);
        assert!(
            (actual - expected).abs() / expected < 0.03,
            "{actual} vs {expected}"
        );
    }
}
