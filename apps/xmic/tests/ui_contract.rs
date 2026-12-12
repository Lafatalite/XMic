use serde_json::Value;
use std::{collections::BTreeSet, fs, path::Path};
fn keys(value: &Value, prefix: &str, result: &mut BTreeSet<String>) {
    if let Some(object) = value.as_object() {
        for (key, value) in object {
            let path = format!("{prefix}{key}");
            result.insert(path.clone());
            keys(value, &format!("{path}."), result);
        }
    }
}
fn locales() -> (Value, Value) {
    (
        serde_json::from_str(include_str!("../assets/zh-CN.json")).unwrap(),
        serde_json::from_str(include_str!("../assets/en.json")).unwrap(),
    )
}
#[test]
fn both_languages_have_the_same_complete_structure() {
    let (zh, en) = locales();
    let (mut left, mut right) = (BTreeSet::new(), BTreeSet::new());
    keys(&zh, "", &mut left);
    keys(&en, "", &mut right);
    assert_eq!(left, right);
    assert!(zh["about"]["notices"].get("npm").is_none());
    assert!(zh["about"].get("webviewDirectory").is_none());
}
#[test]
fn static_native_labels_resolve_in_both_languages() {
    let (zh, en) = locales();
    let source = [
        include_str!("../src/workspace.rs"),
        include_str!("../src/workspace/monitor_routing.rs"),
        include_str!("../src/workspace/chrome.rs"),
        include_str!("../src/workspace/scope.rs"),
        include_str!("../src/workspace/about.rs"),
        include_str!("../src/workspace/updates.rs"),
    ]
    .join("\n");
    for fragment in source.split(".tr(\"").skip(1) {
        let key = fragment.split('"').next().unwrap();
        for language in [&zh, &en] {
            let value = key.split('.').fold(language, |value, key| &value[key]);
            assert!(value.is_string(), "missing label: {key}");
        }
    }
}
#[test]
fn monitor_and_routing_copy_resolves_in_both_languages() {
    let (zh, en) = locales();
    let source = include_str!("../src/workspace/monitor_routing.rs");
    let prefixes = [
        "views.monitor.",
        "views.routing.",
        "routing.",
        "status.",
        "engineOutputs.",
        "dsp.diagnostics.",
        "common.",
        "app.",
    ];
    for key in source.split('"').skip(1).step_by(2).filter(|key| {
        prefixes.iter().any(|prefix| key.starts_with(prefix))
            && !key.ends_with('.')
            && !key.contains('{')
    }) {
        for language in [&zh, &en] {
            let value = key.split('.').fold(language, |value, key| &value[key]);
            assert!(value.is_string(), "missing Monitor/Routing copy: {key}");
        }
    }
}
#[test]
fn about_copy_and_notice_titles_resolve_in_both_languages() {
    let (zh, en) = locales();
    let source = include_str!("../src/workspace/about.rs");
    for key in source
        .split('"')
        .skip(1)
        .step_by(2)
        .filter(|key| key.starts_with("about.") && !key.ends_with('.') && !key.contains('{'))
    {
        for language in [&zh, &en] {
            let value = key.split('.').fold(language, |value, key| &value[key]);
            assert!(value.is_string(), "missing About copy: {key}");
        }
    }
    for id in ["xmic", "thirdParty", "cargo", "webrtc", "lucide"] {
        for language in [&zh, &en] {
            assert!(language["about"]["notices"][id]["title"].is_string());
            assert!(language["about"]["notices"][id]["description"].is_string());
        }
    }
}

#[test]
fn update_controls_and_status_copy_resolve_in_both_languages() {
    let (zh, en) = locales();
    let source = include_str!("../src/workspace/updates.rs");
    assert!(source.contains("ApplicationCommand::DownloadFromUrl(url)"));
    assert!(source.contains("ApplicationCommand::DownloadOfficialUpdate"));
    assert!(!source.contains("mirrorPrefix"));
    assert!(!source.contains("updater.mirrorLabel"));
    assert!(!source.contains("{filename}"));
    for key in source
        .split('"')
        .skip(1)
        .step_by(2)
        .filter(|key| key.starts_with("updater.") && !key.ends_with('.') && !key.contains('{'))
    {
        for language in [&zh, &en] {
            let value = key.split('.').fold(language, |value, key| &value[key]);
            assert!(value.is_string(), "missing update copy: {key}");
        }
    }
    for language in [&zh, &en] {
        for distribution in ["installer", "standalone", "portable"] {
            assert!(language["updater"]["distributions"][distribution].is_string());
        }
    }
}

#[test]
fn aec_nree_control_uses_the_settings_field_and_localizes_each_runtime_status() {
    use xmic_engine_protocol::{EngineSettings, NreeStatus};

    let settings = serde_json::to_value(EngineSettings::default()).unwrap();
    let source = include_str!("../src/workspace.rs");
    let toggle_path = "/dsp/aec/nreeEnabled";
    assert_eq!(
        settings.pointer(toggle_path).and_then(Value::as_bool),
        Some(true)
    );
    assert!(source.contains(&format!("\"{toggle_path}\"")));

    let (zh, en) = locales();
    for status in [
        NreeStatus::Inactive,
        NreeStatus::Disabled,
        NreeStatus::LibraryUnsupported,
        NreeStatus::ModelMissing,
        NreeStatus::ModelRejected,
        NreeStatus::ModelLoaded,
        NreeStatus::Running,
    ] {
        let serialized = serde_json::to_value(status).unwrap();
        let key = serialized.as_str().unwrap();
        assert!(source.contains(&format!("\"dsp.aec.nreeStatus.{key}\"")));
        for language in [&zh, &en] {
            assert!(
                language["dsp"]["aec"]["nreeStatus"][key].is_string(),
                "{key}"
            );
        }
    }
    for language in [&zh, &en] {
        let aec = &language["dsp"]["aec"];
        assert!(
            aec["nreeHelp"]
                .as_str()
                .unwrap()
                .contains("overrides/residual_echo_estimator.tflite")
        );
        assert_ne!(
            aec["nreeStatus"]["modelLoaded"],
            aec["nreeStatus"]["running"]
        );
    }
}

fn numeric_paths(value: &Value, prefix: &str, result: &mut BTreeSet<String>) {
    if value.is_number() {
        result.insert(prefix.into());
    } else if let Some(object) = value.as_object() {
        for (key, value) in object {
            numeric_paths(value, &format!("{prefix}/{key}"), result);
        }
    }
}
#[test]
fn every_numeric_dsp_setting_has_a_native_editor() {
    let value = serde_json::to_value(xmic_engine_protocol::EngineSettings::default()).unwrap();
    let controls: Value = serde_json::from_str(include_str!("../assets/controls.json")).unwrap();
    let mut actual = BTreeSet::new();
    numeric_paths(&value["dsp"], "/dsp", &mut actual);
    let mut editors: BTreeSet<String> = controls
        .as_array()
        .unwrap()
        .iter()
        .map(|control| control["path"].as_str().unwrap().to_owned())
        .collect();
    editors.insert("/dsp/rnnoise/mix".into());
    editors.insert("/dsp/limiter/gainDb".into());
    assert_eq!(actual, editors);
    for control in controls.as_array().unwrap() {
        assert!(
            value
                .pointer(control["path"].as_str().unwrap())
                .unwrap()
                .is_number()
        );
    }
}
#[test]
fn bundled_icons_are_static_svg_and_preserve_their_license() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icons");
    let mut count = 0;
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "svg") {
            let text = fs::read_to_string(&path).unwrap();
            let file_name = path.file_name().unwrap().to_str().unwrap();
            assert!(
                include_str!("../src/assets.rs")
                    .contains(&format!("\"../assets/icons/{file_name}\"")),
                "bundled SVG is unreachable from Assets::load: {file_name}"
            );
            assert!(text.starts_with("<svg"));
            assert!(!text.contains("<script"));
            assert!(!text.contains("href="));
            count += 1;
        }
    }
    assert!(count >= 30);
    assert!(include_str!("../../../third-party/licenses/lucide-ISC.txt").contains("Permission"));
}

#[test]
fn inactive_tray_icon_has_png_frames_for_standard_windows_sizes() {
    let bytes = include_bytes!("../assets/icon-inactive.ico");
    let u16_at = |offset: usize| u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap());
    let u32_at = |offset: usize| u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
    let png_signature = b"\x89PNG\r\n\x1a\n";
    let sizes = [16_u32, 24, 32, 48, 64, 256];

    assert_eq!(u16_at(0), 0, "ICO reserved header must be zero");
    assert_eq!(u16_at(2), 1, "asset must be an ICO file");
    assert_eq!(u16_at(4) as usize, sizes.len());

    for (index, expected_size) in sizes.into_iter().enumerate() {
        let entry = 6 + index * 16;
        let decode_dimension = |byte: u8| if byte == 0 { 256 } else { u32::from(byte) };
        assert_eq!(decode_dimension(bytes[entry]), expected_size);
        assert_eq!(decode_dimension(bytes[entry + 1]), expected_size);
        assert_eq!(u16_at(entry + 4), 1, "frame must have one color plane");
        assert_eq!(u16_at(entry + 6), 32, "frame must preserve 32-bit alpha");

        let payload_size = u32_at(entry + 8) as usize;
        let payload_offset = u32_at(entry + 12) as usize;
        let end = payload_offset
            .checked_add(payload_size)
            .expect("ICO frame offset overflow");
        assert!(end <= bytes.len(), "frame payload must be inside the ICO");
        let png = &bytes[payload_offset..end];
        assert!(png.starts_with(png_signature), "frame must be PNG-backed");
        let png_width = u32::from_be_bytes(png[16..20].try_into().unwrap());
        let png_height = u32::from_be_bytes(png[20..24].try_into().unwrap());
        assert_eq!((png_width, png_height), (expected_size, expected_size));
    }
}

#[test]
fn diagnostic_bindings_use_real_metrics_and_localized_labels() {
    let bindings: Value = serde_json::from_str(include_str!("../assets/diagnostics.json")).unwrap();
    let metrics = serde_json::to_value(xmic_engine_protocol::EngineMetrics::default()).unwrap();
    let (zh, en) = locales();
    assert!(bindings.as_array().unwrap().len() >= 25);
    for binding in bindings.as_array().unwrap() {
        let metric = binding["metric"].as_str().unwrap();
        assert!(metrics.get(metric).is_some(), "{metric}");
        for language in [&zh, &en] {
            for field in ["label", "help"] {
                let key = binding[field].as_str().unwrap();
                if key.is_empty() {
                    continue;
                }
                let value = key.split('.').fold(language, |v, k| &v[k]);
                assert!(value.is_string(), "{key}");
            }
        }
    }
}
