use std::{
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use xmic_platform_api::{AudioPlatform, EndpointDescriptor};
use xmic_platform_windows::{start_device_change_monitor, DeviceChangeMonitor, WasapiPlatform};

#[cfg(test)]
type TestEndpointResults =
    Mutex<std::collections::VecDeque<Result<Vec<EndpointDescriptor>, String>>>;

const STARTUP_WINDOW: Duration = Duration::from_secs(30);
const STARTUP_REFRESH: Duration = Duration::from_secs(2);
const RECOVERY_REFRESH: Duration = Duration::from_secs(3);
const IDLE_REFRESH: Duration = Duration::from_secs(60);

/// Notifications invalidate the snapshot immediately. Also bound its lifetime because Windows
/// can successfully enumerate a partial device list before the audio service finishes starting.
pub struct EndpointCache {
    started: Instant,
    monitor: Option<DeviceChangeMonitor>,
    cached: Mutex<Option<Snapshot>>,
    #[cfg(test)]
    test_results: Option<TestEndpointResults>,
}

struct Snapshot {
    generation: u64,
    captured: Instant,
    endpoints: Arc<Vec<EndpointDescriptor>>,
}

impl Default for EndpointCache {
    fn default() -> Self {
        Self::new()
    }
}

impl EndpointCache {
    /// A monitor that refuses to start is not fatal: with no invalidation signal the cache
    /// enumerates every time, which is exactly what it replaced.
    pub fn new() -> Self {
        Self {
            started: Instant::now(),
            monitor: start_device_change_monitor().ok(),
            cached: Mutex::new(None),
            #[cfg(test)]
            test_results: None,
        }
    }

    #[cfg(test)]
    pub(super) fn with_test_results(
        results: impl IntoIterator<Item = Result<Vec<EndpointDescriptor>, String>>,
    ) -> Self {
        Self {
            started: Instant::now(),
            monitor: None,
            cached: Mutex::new(None),
            test_results: Some(Mutex::new(results.into_iter().collect())),
        }
    }

    pub fn endpoints(&self) -> Result<Arc<Vec<EndpointDescriptor>>, String> {
        self.poll(false)
    }

    pub(crate) fn invalidate(&self) {
        *lock_unpoisoned(&self.cached) = None;
    }

    pub(crate) fn poll(
        &self,
        waiting_for_devices: bool,
    ) -> Result<Arc<Vec<EndpointDescriptor>>, String> {
        self.poll_at(Instant::now(), self.generation(), waiting_for_devices)
    }

    fn poll_at(
        &self,
        now: Instant,
        generation: Option<u64>,
        waiting_for_devices: bool,
    ) -> Result<Arc<Vec<EndpointDescriptor>>, String> {
        let Some(generation) = generation else {
            return self.enumerate().map(Arc::new);
        };
        // Held across the enumeration on purpose: a second caller that arrives meanwhile waits, then
        // finds the snapshot this one stored and skips its own enumeration.
        let mut cached = lock_unpoisoned(&self.cached);
        if let Some(snapshot) = cached.as_ref() {
            let max_age = if snapshot.captured.duration_since(self.started) < STARTUP_WINDOW {
                STARTUP_REFRESH
            } else if waiting_for_devices || snapshot.endpoints.is_empty() {
                RECOVERY_REFRESH
            } else {
                IDLE_REFRESH
            };
            if snapshot.generation == generation && now.duration_since(snapshot.captured) < max_age
            {
                return Ok(Arc::clone(&snapshot.endpoints));
            }
        }
        // A failed scan must be retried on the next poll even if the recovery policy changes.
        *cached = None;
        let endpoints = Arc::new(self.enumerate()?);
        // Keep the pre-scan generation so notifications during enumeration are not lost.
        *cached = Some(Snapshot {
            generation,
            captured: now,
            endpoints: Arc::clone(&endpoints),
        });
        Ok(endpoints)
    }

    /// `None` when there is nothing left to invalidate the cache with, so the caller has to
    /// enumerate.
    fn generation(&self) -> Option<u64> {
        #[cfg(test)]
        if self.test_results.is_some() {
            return Some(0);
        }
        self.monitor
            .as_ref()
            .filter(|monitor| !monitor.worker_finished())
            .map(DeviceChangeMonitor::generation)
    }

    fn enumerate(&self) -> Result<Vec<EndpointDescriptor>, String> {
        #[cfg(test)]
        if let Some(results) = &self.test_results {
            return lock_unpoisoned(results)
                .pop_front()
                .expect("unexpected endpoint enumeration");
        }
        WasapiPlatform::new()
            .active_endpoints()
            .map_err(|error| error.to_string())
    }
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use xmic_platform_api::DataFlow;

    fn render() -> EndpointDescriptor {
        EndpointDescriptor {
            platform: "windows".into(),
            id: "test-render".into(),
            group_id: None,
            friendly_name: "Synthetic render".into(),
            flow: DataFlow::Render,
            default_roles: vec![],
        }
    }

    #[test]
    fn test_results_fail_once_then_allow_a_later_success() {
        let endpoint = render();
        let cache = EndpointCache::with_test_results([
            Err("synthetic endpoint failure".to_owned()),
            Ok(vec![endpoint.clone()]),
        ]);

        assert_eq!(cache.endpoints().unwrap_err(), "synthetic endpoint failure");
        assert_eq!(&*cache.endpoints().unwrap(), &[endpoint]);
    }

    #[test]
    fn late_devices_and_default_roles_are_discovered_without_notifications() {
        let mut ready = render();
        ready
            .default_roles
            .push(xmic_platform_api::DeviceRole::Multimedia);
        let cache = EndpointCache::with_test_results([
            Ok(vec![]),
            Ok(vec![render()]),
            Ok(vec![ready.clone()]),
        ]);
        let poll = |seconds, waiting| {
            cache
                .poll_at(
                    cache.started + Duration::from_secs(seconds),
                    Some(0),
                    waiting,
                )
                .unwrap()
        };
        assert!(poll(0, false).is_empty());
        assert!(poll(1, false).is_empty());
        let partial = poll(2, false);
        assert_eq!(&*partial, &[render()]);
        assert!(Arc::ptr_eq(&partial, &poll(3, false)));
        assert_eq!(&*poll(4, true), &[ready]);
    }

    #[test]
    fn delayed_route_and_empty_list_recheck_quickly_after_startup() {
        for (initial, waiting) in [(vec![render()], true), (vec![], false)] {
            let cache = EndpointCache::with_test_results([Ok(initial), Ok(vec![render()])]);
            let start = cache.started + STARTUP_WINDOW;
            let poll = |t| cache.poll_at(t, Some(7), waiting).unwrap();
            let first = poll(start);
            assert!(Arc::ptr_eq(&first, &poll(start + Duration::from_secs(2))));
            assert!(!Arc::ptr_eq(&first, &poll(start + Duration::from_secs(3))));
        }
    }

    #[test]
    fn healthy_cache_expires_but_notifications_and_manual_refresh_take_priority() {
        let cache = EndpointCache::with_test_results((0..4).map(|_| Ok(vec![render()])));
        let start = cache.started + STARTUP_WINDOW;
        let poll = |seconds, generation| {
            cache
                .poll_at(
                    start + Duration::from_secs(seconds),
                    Some(generation),
                    false,
                )
                .unwrap()
        };
        let first = poll(0, 0);
        assert!(Arc::ptr_eq(&first, &poll(59, 0)));
        let periodic = poll(60, 0);
        assert!(!Arc::ptr_eq(&first, &periodic));
        let notified = poll(61, 1);
        assert!(!Arc::ptr_eq(&periodic, &notified));
        cache.invalidate();
        assert!(!Arc::ptr_eq(&notified, &poll(61, 1)));
    }

    #[test]
    fn failed_rescan_cannot_restore_a_stale_snapshot() {
        let cache = EndpointCache::with_test_results([
            Ok(vec![render()]),
            Err("audio service unavailable".into()),
            Ok(vec![]),
            Ok(vec![render()]),
        ]);
        let start = cache.started + STARTUP_WINDOW;
        cache.poll_at(start, Some(0), false).unwrap();
        let due = start + RECOVERY_REFRESH;
        assert!(cache.poll_at(due, Some(0), true).is_err());
        assert!(cache.poll_at(due, Some(0), false).unwrap().is_empty());
        assert_eq!(&*cache.poll_at(due, None, false).unwrap(), &[render()]);
    }
}
