//! Static game content: what exists, what it does, and the numbers behind it.

mod bestiary;
mod classes;
mod items;
mod regions;
mod syscalls;

pub use bestiary::*;
pub use classes::*;
pub use items::*;
pub use regions::*;
pub use syscalls::*;

// ---- memory pressure -------------------------------------------------------

/// Total memory of a floor, in megabytes.
pub const FLOOR_RAM: i32 = 256;
/// The player's memory that a floor's starting pressure allows for. Carry
/// more than this on to a floor and it starts that much fuller; carry less
/// and there is room to spare.
pub const NOMINAL_PLAYER_RSS: i32 = 48;
/// How far ahead the arrival of the OOM killer is forecast, in ticks.
pub const OOM_FORECAST: u32 = 60;
/// With memory exhausted and no killable process, the machine lasts this
/// many more ticks.
pub const PANIC_GRACE: u32 = 40;
/// Pressure, in permille, at which kswapd starts reclaiming the map.
pub const KSWAPD_ON: i32 = 600;
/// Pressure at which the log warns that the OOM killer is close.
pub const PRESSURE_CRITICAL: i32 = 800;
/// Pressure at which the OOM killer is invoked.
pub const OOM_ON: i32 = 900;
/// The OOM killer leaves once pressure is back below this.
pub const OOM_OFF: i32 = 800;

// The thresholds only make sense in this order, and every floor must start
// below the point where kswapd wakes.
const _: () = {
    assert!(KSWAPD_ON < PRESSURE_CRITICAL && PRESSURE_CRITICAL < OOM_ON);
    assert!(OOM_OFF < OOM_ON);
    let mut i = 0;
    while i < Region::ALL.len() {
        assert!(Region::ALL[i].start_pressure() < KSWAPD_ON);
        i += 1;
    }
};

/// kswapd never takes more cells than this in one tick, before the region's
/// multiplier: the map goes steadily, not all at once.
pub const RECLAIM_MAX_RATE: usize = 3;

/// How many cells kswapd reclaims in one tick at a given pressure, before
/// the region's multiplier.
pub fn reclaim_rate(pressure: i32) -> usize {
    if pressure < KSWAPD_ON {
        0
    } else {
        (1 + ((pressure - KSWAPD_ON) / 100) as usize).min(RECLAIM_MAX_RATE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reclaim_speeds_up_with_pressure() {
        assert_eq!(reclaim_rate(KSWAPD_ON - 1), 0);
        assert_eq!(reclaim_rate(KSWAPD_ON), 1);
        assert!(reclaim_rate(OOM_ON) > reclaim_rate(KSWAPD_ON + 100));
    }
}
