//! Daemon-only discovery helpers. The scan itself lives in `shared.rs` so the
//! config studio's fallback takeover opens the same pads the daemon would.

use evdev::Device;
use std::collections::{HashMap, HashSet};

pub(super) fn hotplug_diff<T: Clone + Eq + std::hash::Hash>(
    desired: &[T],
    active: &HashSet<T>,
) -> (Vec<T>, Vec<T>) {
    let desired_set: HashSet<&T> = desired.iter().collect();
    let start = desired
        .iter()
        .filter(|item| !active.contains(*item))
        .cloned()
        .collect();
    let stop = active
        .iter()
        .filter(|item| !desired_set.contains(item))
        .cloned()
        .collect();
    (start, stop)
}

pub(super) fn device_axis_ranges(device: &Device) -> HashMap<u16, (i32, i32)> {
    device
        .get_absinfo()
        .ok()
        .into_iter()
        .flatten()
        .map(|(code, info)| (code.0, (info.minimum(), info.maximum())))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn hotplug_diff_starts_new_and_stops_removed_devices() {
        let a = PathBuf::from("/dev/input/by-id/a-event-joystick");
        let b = PathBuf::from("/dev/input/by-id/b-event-joystick");
        let c = PathBuf::from("/dev/input/by-id/c-event-joystick");

        let (start, stop) = hotplug_diff(
            &[a.clone(), b.clone()],
            &HashSet::from([b.clone(), c.clone()]),
        );
        assert_eq!(start, vec![a.clone()]);
        assert_eq!(stop, vec![c]);

        let (start, stop) = hotplug_diff(std::slice::from_ref(&a), &HashSet::from([a.clone()]));
        assert!(start.is_empty());
        assert!(stop.is_empty());
    }
}
