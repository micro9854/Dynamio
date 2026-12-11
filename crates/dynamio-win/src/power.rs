//! Battery status.

use dynamio_core::PowerState;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

pub fn status() -> PowerState {
    let mut s = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut s) }.is_err() {
        return PowerState::default();
    }
    // BatteryFlag 128 = no system battery; 255 = unknown.
    let has_battery = s.BatteryFlag != 128 && s.BatteryFlag != 255 && s.BatteryLifePercent <= 100;
    PowerState {
        battery: has_battery.then_some(s.BatteryLifePercent),
        charging: s.ACLineStatus == 1,
    }
}
