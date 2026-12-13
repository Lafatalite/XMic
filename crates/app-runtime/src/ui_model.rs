//! Presentation calculations shared by native views.

#[derive(Debug, Clone, PartialEq)]
pub struct SettingsDraft<T> {
    pub settings: Option<T>,
    pub dirty: bool,
}

impl<T> SettingsDraft<T> {
    pub fn new(settings: Option<T>) -> Self {
        Self {
            settings,
            dirty: false,
        }
    }

    pub fn edit(&mut self, update: impl FnOnce(&mut T)) {
        if let Some(settings) = &mut self.settings {
            update(settings);
        }
        self.dirty = true;
    }

    pub fn accept_snapshot(&mut self, settings: T, force: bool) {
        if !self.dirty || force {
            self.settings = Some(settings);
        }
    }

    pub fn replace(&mut self, settings: T) {
        *self = Self::new(Some(settings));
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ViewId {
    #[default]
    Monitor,
    Routing,
    Processing,
    About,
}

pub const VIEWS: [ViewId; 4] = [
    ViewId::Monitor,
    ViewId::Routing,
    ViewId::Processing,
    ViewId::About,
];

/// Use the same frame budget as the audio worker when previewing draft changes.
pub fn estimated_processing_latency_ms(
    settings: &xmic_engine_protocol::EngineSettings,
) -> Option<usize> {
    xmic_engine_runtime::processing_latency_frames(&settings.dsp)
        .ok()?
        .checked_mul(xmic_engine_core::DSP_FRAME_DURATION_MS)
}

pub fn marker_offset(viewport_height: f32) -> f32 {
    (viewport_height * 0.28).min(180.0)
}

pub fn active_view_at(scroll_top: f32, marker: f32, section_tops: &[f32]) -> ViewId {
    let mut active = ViewId::Monitor;
    for (view, top) in VIEWS.iter().zip(section_tops) {
        if top.is_finite() && *top <= scroll_top + marker {
            active = *view;
        }
    }
    active
}

pub fn meter_fill_percent(peak: Option<f32>, active: bool) -> f32 {
    if !active {
        return 0.;
    }
    let Some(peak) = peak.filter(|v| v.is_finite()) else {
        return 0.;
    };
    (((peak + 55.) / 55.).clamp(0., 1.).powf(2.2) * 100.).round()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latency_preview_matches_the_low_latency_chain_and_guard() {
        let mut settings = xmic_engine_protocol::EngineSettings::default();
        settings.dsp.aec.preset = xmic_engine_protocol::AecPreset::Balanced;
        assert_eq!(estimated_processing_latency_ms(&settings), Some(40));
        settings.dsp.aec.preset = xmic_engine_protocol::AecPreset::Strong;
        assert_eq!(estimated_processing_latency_ms(&settings), Some(110));
        settings.dsp.vad_gate.enabled = false;
        assert_eq!(estimated_processing_latency_ms(&settings), Some(10));
    }

    #[test]
    fn clean_draft_follows_snapshots() {
        let mut draft = SettingsDraft::new(Some(1));
        draft.accept_snapshot(2, false);
        assert_eq!(draft.settings, Some(2));
        assert!(!draft.dirty);
    }

    #[test]
    fn in_flight_snapshot_cannot_overwrite_edits() {
        let mut draft = SettingsDraft::new(Some(1));
        draft.edit(|value| *value = 2);
        draft.accept_snapshot(3, false);
        assert_eq!(draft.settings, Some(2));
        assert!(draft.dirty);
    }

    #[test]
    fn forced_snapshot_does_not_acknowledge_edits() {
        let mut draft = SettingsDraft::new(Some(1));
        draft.edit(|value| *value = 2);
        draft.accept_snapshot(3, true);
        assert_eq!(draft.settings, Some(3));
        assert!(draft.dirty);
    }

    #[test]
    fn successful_apply_and_discard_replace_and_clear_draft() {
        let mut draft = SettingsDraft::new(Some(1));
        draft.edit(|value| *value = 2);
        draft.replace(3);
        assert_eq!(draft, SettingsDraft::new(Some(3)));
    }

    #[test]
    fn meter_compresses_room_noise_and_ignores_invalid_data() {
        assert_eq!(meter_fill_percent(None, true), 0.);
        assert_eq!(meter_fill_percent(Some(f32::NAN), true), 0.);
        assert_eq!(meter_fill_percent(Some(0.), false), 0.);
        assert_eq!(meter_fill_percent(Some(0.), true), 100.);
        assert!(meter_fill_percent(Some(-30.), true) < 20.);
        assert!(meter_fill_percent(Some(-10.), true) > 60.);
    }

    #[test]
    fn scroll_marker_matches_existing_workspace() {
        assert_eq!(marker_offset(500.), 140.);
        assert_eq!(marker_offset(1000.), 180.);
        let sections = [0., 400., 800., 1200.];
        assert_eq!(active_view_at(259., 140., &sections), ViewId::Monitor);
        assert_eq!(active_view_at(260., 140., &sections), ViewId::Routing);
        assert_eq!(active_view_at(1100., 140., &sections), ViewId::About);
        assert_eq!(active_view_at(0., 0., &[f32::NAN]), ViewId::Monitor);
    }
}
