//! Presentation and draft selection for the original Monitor/Routing controls.
use xmic_app_runtime::route_validation::{
    physical_capture_conflicts, same_known_group, standard_vb_cable_pair,
};
use xmic_engine_protocol::{EngineSettings, VirtualDeviceMode};
use xmic_platform_api::{DataFlow, DeviceRole, EndpointDescriptor};

pub(super) fn physical_capture_options<'a>(
    settings: &EngineSettings,
    endpoints: &'a [EndpointDescriptor],
) -> Vec<&'a EndpointDescriptor> {
    endpoints
        .iter()
        .filter(|e| {
            e.flow == DataFlow::Capture && !physical_capture_conflicts(settings, e, endpoints)
        })
        .collect()
}

pub(super) fn known_cable_offline(
    settings: &EngineSettings,
    endpoints: &[EndpointDescriptor],
) -> bool {
    settings.virtual_device_mode == Some(VirtualDeviceMode::VbCable)
        && standard_vb_cable_pair(endpoints).is_none()
        && settings.known_vb_cable_pair.as_ref().is_some_and(|known| {
            settings.output_endpoint_id.as_deref() == Some(known.render_endpoint_id.as_str())
                && settings.virtual_capture_endpoint_id.as_deref()
                    == Some(known.capture_endpoint_id.as_str())
        })
}

pub(super) fn effective_virtual_mode(
    settings: &EngineSettings,
    endpoints: &[EndpointDescriptor],
) -> VirtualDeviceMode {
    if settings.virtual_device_mode == Some(VirtualDeviceMode::Custom) {
        VirtualDeviceMode::Custom
    } else if standard_vb_cable_pair(endpoints).is_some()
        || known_cable_offline(settings, endpoints)
    {
        VirtualDeviceMode::VbCable
    } else {
        VirtualDeviceMode::Custom
    }
}

pub(super) fn select_virtual_mode(
    settings: &mut EngineSettings,
    endpoints: &[EndpointDescriptor],
    mode: VirtualDeviceMode,
) {
    if mode == VirtualDeviceMode::VbCable {
        if let Some(pair) = standard_vb_cable_pair(endpoints) {
            settings.virtual_device_mode = Some(mode);
            settings.output_endpoint_id = Some(pair.render.id.clone());
            settings.virtual_capture_endpoint_id = Some(pair.capture.id.clone());
        }
    } else {
        if settings.virtual_device_mode != Some(mode) {
            settings.output_endpoint_id = None;
            settings.virtual_capture_endpoint_id = None;
        }
        settings.virtual_device_mode = Some(mode);
    }
}

pub(super) fn select_custom_render(
    settings: &mut EngineSettings,
    endpoints: &[EndpointDescriptor],
    output_id: Option<String>,
) {
    let cable = standard_vb_cable_pair(endpoints);
    let render = endpoints.iter().find(|e| Some(&e.id) == output_id.as_ref());
    let mut matches = endpoints.iter().filter(|capture| {
        capture.flow == DataFlow::Capture
            && Some(&capture.id) != settings.capture_endpoint_id.as_ref()
            && !cable.is_some_and(|pair| pair.capture.id == capture.id)
            && render.is_some_and(|render| same_known_group(render, capture))
    });
    let first = matches.next();
    let inferred = first
        .filter(|_| matches.next().is_none())
        .map(|e| e.id.clone());
    let capture_id = inferred.or_else(|| {
        (settings.virtual_device_mode == Some(VirtualDeviceMode::Custom))
            .then(|| settings.virtual_capture_endpoint_id.clone())
            .flatten()
    });
    settings.output_endpoint_id = output_id;
    select_custom_capture(settings, capture_id);
}

pub(super) fn select_custom_capture(settings: &mut EngineSettings, capture_id: Option<String>) {
    settings.virtual_capture_endpoint_id = capture_id;
    settings.virtual_device_mode = Some(VirtualDeviceMode::Custom);
}

pub(super) fn select_follow_default(
    settings: &mut EngineSettings,
    endpoints: &[EndpointDescriptor],
    follow: bool,
) {
    settings.follow_default_render = follow;
    settings.render_endpoint_id = if follow {
        None
    } else {
        settings.render_endpoint_id.clone().or_else(|| {
            endpoints
                .iter()
                .find(|e| {
                    e.flow == DataFlow::Render && e.default_roles.contains(&DeviceRole::Multimedia)
                })
                .or_else(|| endpoints.iter().find(|e| e.flow == DataFlow::Render))
                .map(|e| e.id.clone())
        })
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use xmic_app_runtime::route_validation::{configuration_issue, custom_pair_confirmed};
    use xmic_engine_protocol::{
        ConfigurationIssue, TrustedVirtualAudioPair, VirtualDeviceIssueReason,
    };
    fn endpoint(id: &str, flow: DataFlow, name: &str, group: Option<&str>) -> EndpointDescriptor {
        EndpointDescriptor {
            platform: "windows".into(),
            id: id.into(),
            group_id: group.map(str::to_owned),
            friendly_name: name.into(),
            flow,
            default_roles: vec![],
        }
    }
    fn endpoints() -> Vec<EndpointDescriptor> {
        vec![
            endpoint("speakers", DataFlow::Render, "Speakers", None),
            endpoint("mic", DataFlow::Capture, "USB microphone", None),
            endpoint("write", DataFlow::Render, "CABLE Input", None),
            endpoint("read", DataFlow::Capture, "CABLE Output", None),
            endpoint(
                "custom-write",
                DataFlow::Render,
                "Virtual write",
                Some("custom"),
            ),
            endpoint(
                "custom-read",
                DataFlow::Capture,
                "Virtual read",
                Some("custom"),
            ),
        ]
    }
    #[test]
    fn route_draft_switches_pairs_atomically_and_preserves_applied_settings() {
        let applied = EngineSettings {
            capture_endpoint_id: Some("mic".into()),
            ..Default::default()
        };
        let mut draft = applied.clone();
        select_virtual_mode(&mut draft, &endpoints(), VirtualDeviceMode::VbCable);
        assert_eq!(draft.output_endpoint_id.as_deref(), Some("write"));
        assert_eq!(draft.virtual_capture_endpoint_id.as_deref(), Some("read"));
        assert_eq!(applied.output_endpoint_id, None);
        select_virtual_mode(&mut draft, &endpoints(), VirtualDeviceMode::Custom);
        assert_eq!(draft.output_endpoint_id, None);
        assert_eq!(draft.virtual_capture_endpoint_id, None);
        select_custom_render(&mut draft, &endpoints(), Some("custom-write".into()));
        assert_eq!(
            draft.virtual_capture_endpoint_id.as_deref(),
            Some("custom-read")
        );
        assert_eq!(
            configuration_issue(&draft, &endpoints()),
            Some(ConfigurationIssue::VirtualDeviceRequired {
                reason: VirtualDeviceIssueReason::CustomPairUnconfirmed
            })
        );
        assert_eq!(draft.capture_endpoint_id, applied.capture_endpoint_id);
    }
    #[test]
    fn selecting_custom_read_first_sets_custom_mode_without_trusting_the_pair() {
        let mut draft = EngineSettings::default();
        select_custom_capture(&mut draft, Some("custom-read".into()));
        assert_eq!(draft.virtual_device_mode, Some(VirtualDeviceMode::Custom));
        assert_eq!(
            draft.virtual_capture_endpoint_id.as_deref(),
            Some("custom-read")
        );
        assert!(draft.output_endpoint_id.is_none());
        assert!(!custom_pair_confirmed(&draft, &endpoints()));
        assert_eq!(
            configuration_issue(&draft, &endpoints()),
            Some(ConfigurationIssue::VirtualDeviceRequired {
                reason: VirtualDeviceIssueReason::CustomPairIncomplete,
            }),
        );
    }
    #[test]
    fn custom_physical_choices_exclude_only_the_virtual_return_and_cable() {
        let mut draft = EngineSettings {
            capture_endpoint_id: Some("mic".into()),
            ..Default::default()
        };
        let mut devices = endpoints();
        devices.push(endpoint(
            "hardware-in",
            DataFlow::Capture,
            "Hardware input",
            Some("custom"),
        ));
        select_custom_capture(&mut draft, Some("custom-read".into()));
        select_custom_render(&mut draft, &devices, Some("custom-write".into()));
        assert_eq!(
            physical_capture_options(&draft, &devices)
                .iter()
                .map(|e| e.id.as_str())
                .collect::<Vec<_>>(),
            vec!["mic", "hardware-in"]
        );
    }
    #[test]
    fn follow_default_draft_resolves_reference_and_clears_fixed_id() {
        let mut draft = EngineSettings::default();
        select_follow_default(&mut draft, &endpoints(), false);
        assert_eq!(draft.render_endpoint_id.as_deref(), Some("speakers"));
        select_follow_default(&mut draft, &endpoints(), true);
        assert_eq!(draft.render_endpoint_id, None);
        assert!(draft.follow_default_render);
    }
    #[test]
    fn offline_trusted_custom_pair_is_retained_for_recovery() {
        let mut draft = EngineSettings {
            virtual_device_mode: Some(VirtualDeviceMode::Custom),
            output_endpoint_id: Some("gone-write".into()),
            virtual_capture_endpoint_id: Some("gone-read".into()),
            ..Default::default()
        };
        draft
            .trusted_virtual_audio_pairs
            .push(TrustedVirtualAudioPair {
                render_endpoint_id: "gone-write".into(),
                capture_endpoint_id: "gone-read".into(),
                render_name: "Virtual write".into(),
                capture_name: "Virtual read".into(),
            });
        assert!(custom_pair_confirmed(&draft, &endpoints()));
        assert_eq!(
            effective_virtual_mode(&draft, &endpoints()),
            VirtualDeviceMode::Custom
        );
        assert_eq!(configuration_issue(&draft, &endpoints()), None);
        select_virtual_mode(&mut draft, &endpoints(), VirtualDeviceMode::Custom);
        assert_eq!(draft.output_endpoint_id.as_deref(), Some("gone-write"));
    }
}
