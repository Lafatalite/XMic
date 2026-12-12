//! Measurement of the synthetic UI fixture using the actual GPUI paint bounds.
use gpui::*;
use serde_json::{Value, json};
use std::{cell::RefCell, path::PathBuf};

#[derive(Default)]
struct Frame {
    output: Option<PathBuf>,
    state: Value,
    elements: Vec<Value>,
    sequence: u64,
    identity: Value,
    key_events: Vec<Value>,
    #[cfg(test)]
    native_key_down_sequence: u64,
    #[cfg(test)]
    native_key_down_receipt: Value,
}
thread_local! {
    static FRAME: RefCell<Frame> = RefCell::new(Frame::default());
}

pub(super) fn begin(fixture: bool, state: Value, window: &Window) {
    FRAME.with_borrow_mut(|frame| {
        frame.output = fixture
            .then(|| std::env::var_os("XMIC_UI_FIXTURE_EVIDENCE"))
            .flatten()
            .map(PathBuf::from);
        if frame.output.is_some() {
            frame.sequence += 1;
            frame.identity = json!({"processId":std::process::id(),"sequence":frame.sequence,
                "observedAtUnixNanos":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos().to_string(),
                "viewport":{"width":f32::from(window.viewport_size().width),"height":f32::from(window.viewport_size().height)},
                "scaleFactor":window.scale_factor()});
        }
        frame.state = state;
        frame.elements.clear();
    });
}

pub(super) fn key(phase: &str, key: &Keystroke, focus: Option<String>) {
    FRAME.with_borrow_mut(|frame| {
        if frame.output.is_some() && frame.key_events.len() < 64 {
            frame
                .key_events
                .push(json!({"phase":phase,"key":key.key,"focus":focus,
                "control":key.modifiers.control,"shift":key.modifiers.shift,
                "alt":key.modifiers.alt,"platform":key.modifiers.platform}));
        }
        #[cfg(test)]
        if frame.output.is_some() && frame.state.get("nativeWidgetTest").is_some() && phase == "Down"
        {
            frame.native_key_down_sequence += 1;
            frame.native_key_down_receipt = json!({"sequence":frame.native_key_down_sequence,
                "key":key.key,"focus":focus,"control":key.modifiers.control,
                "shift":key.modifiers.shift,"alt":key.modifiers.alt,"platform":key.modifiers.platform});
        }
    });
}

#[cfg(test)]
pub(super) fn native_test_frame(output: PathBuf, mut state: Value) {
    FRAME.with_borrow_mut(|frame| {
        frame.output = Some(output);
        // begin replaces state on each render; only actual Down capture advances this receipt.
        state["keyDownReceipt"] = frame.native_key_down_receipt.clone();
        frame.state["nativeWidgetTest"] = state;
    });
}

fn rect(bounds: Bounds<Pixels>) -> Value {
    json!({"x":f32::from(bounds.origin.x),"y":f32::from(bounds.origin.y),
        "width":f32::from(bounds.size.width),"height":f32::from(bounds.size.height)})
}
fn enabled() -> bool {
    FRAME.with_borrow(|frame| frame.output.is_some())
}
fn record(mut entry: Value, bounds: Bounds<Pixels>, window: &Window) {
    FRAME.with_borrow_mut(|frame| {
        if frame.output.is_none() {
            return;
        }
        let mask = window.content_mask().bounds;
        let clipped = bounds.intersect(&mask);
        if clipped.size.width <= px(0.) || clipped.size.height <= px(0.) {
            return;
        }
        entry["bounds"] = rect(bounds);
        entry["clipped"] = rect(clipped);
        entry["contentMask"] = rect(mask);
        frame.elements.push(entry);
    });
}
pub(super) fn control(
    id: &str,
    disabled: bool,
    state: Value,
    bounds: Bounds<Pixels>,
    window: &Window,
) {
    record(
        json!({"category":"control","id":id,"disabled":disabled,"state":state}),
        bounds,
        window,
    );
}
pub(super) fn chart(bounds: Bounds<Pixels>, window: &Window) {
    record(
        json!({"category":"anchor","id":"monitor-chart"}),
        bounds,
        window,
    );
}
pub(super) fn finish() {
    FRAME.with_borrow(|frame| {
        if let Some(output) = &frame.output {
            let report = json!({"synthetic":true,"backendStarted":false,
                "provenance":"Actual GPUI shaped layout, glyph origins and content masks; character design ink is separately qualified",
                "frame":frame.identity,"paintComplete":true,
                "state":frame.state,"elements":frame.elements,"keyEvents":frame.key_events});
            if let Ok(bytes) = serde_json::to_vec_pretty(&report) {
                let _ = std::fs::write(output, bytes);
            }
        }
    });
}

pub(super) fn marker(id: impl Into<SharedString>) -> impl IntoElement {
    let id = id.into();
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            if enabled() {
                record(
                    json!({"category":"anchor","id":id.as_ref()}),
                    bounds,
                    window,
                );
            }
        },
    )
    .absolute()
    .inset_0()
}
pub(super) fn anchor(id: impl Into<SharedString>, element: Div) -> Div {
    let id = id.into();
    element.relative().child(
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                record(
                    json!({"category":"anchor","id":id.as_ref()}),
                    bounds,
                    window,
                );
            },
        )
        .absolute()
        .inset_0(),
    )
}

// Fixture measurements use the already-shaped GPUI layout; they never reshape the UI.
fn shaped_text_evidence(
    layout: &TextLayout,
    style: &TextStyle,
    window: &Window,
    cx: &App,
) -> Value {
    const MAX_GLYPHS: usize = 2048;
    const MAX_FONT_RUNS: usize = 256;
    let text = layout.text();
    let bounds = layout.bounds();
    let line_height = layout.line_height();
    let mask = window.content_mask().bounds;
    let mut hard_start = 0;
    let mut top = bounds.origin.y;
    let mut lines = Vec::new();
    let mut glyphs = Vec::new();
    let mut fonts = Vec::new();
    let mut source_coverage = Vec::new();
    let mut total_font_runs = 0usize;
    let mut total_glyphs: usize = 0;
    let mut layers = Vec::new();
    for (hard_line_index, hard_line) in text.split('\n').enumerate() {
        let Some(wrapped) = layout.line_layout_for_index(hard_start) else {
            break;
        };
        let shaped = &wrapped.unwrapped_layout;
        let flat = shaped
            .runs
            .iter()
            .enumerate()
            .flat_map(|(run_ix, run)| {
                run.glyphs
                    .iter()
                    .enumerate()
                    .map(move |(glyph_ix, glyph)| (run_ix, glyph_ix, run.font_id, glyph))
            })
            .collect::<Vec<_>>();
        let clusters = shaped.observed_text_clusters();
        source_coverage.push(json!({
            "hardLine":hard_line_index,"byteOrigin":hard_start,"text":hard_line,
            "status":if clusters.is_some(){"checked-complete-source-clusters"}else{"unknown"},
            "visibility":"unknown: source coverage does not establish visible glyph coverage",
            "clusters":clusters.filter(|items|items.len()<=MAX_GLYPHS).map(|items|items.iter().map(|cluster|json!({
                "run":cluster.run_index,"glyphStart":cluster.glyph_range.start,"glyphEnd":cluster.glyph_range.end,
                "byteStart":hard_start+cluster.byte_range.start,"byteEnd":hard_start+cluster.byte_range.end,
                "hardLineUtf16Start":cluster.utf16_range.start,"hardLineUtf16End":cluster.utf16_range.end
            })).collect::<Vec<_>>()),
            "clustersOmitted":clusters.map_or(0,|items|if items.len()>MAX_GLYPHS{items.len()}else{0})
        }));
        for (run_index, run) in shaped.runs.iter().enumerate() {
            total_font_runs += 1;
            if fonts.len() >= MAX_FONT_RUNS {
                continue;
            }
            let descriptor = cx.text_system().get_font_for_id(run.font_id);
            let families = cx.text_system().font_family_names_for_id(run.font_id);
            fonts.push(
                json!({"hardLine":hard_line_index,"byteOrigin":hard_start,"run":run_index,
                "fontId":format!("{:?}",run.font_id),"glyphCount":run.glyphs.len(),
                "descriptorFamily":descriptor.as_ref().map(|font|font.family.as_ref()),
                "descriptorWeight":descriptor.as_ref().map(|font|font.weight.0),
                "familyNamesComplete":families.is_some(),"familyNames":families,
                "familyEvidenceSource":"retained-raster-face"}),
            );
        }
        let layer = Bounds::new(
            point(bounds.origin.x, top),
            size(
                shaped.width,
                line_height * (wrapped.wrap_boundaries.len() + 1),
            ),
        );
        layers.push(json!({"bounds":rect(layer),"clipped":rect(layer.intersect(&mask))}));
        let mut starts = vec![0];
        for boundary in &wrapped.wrap_boundaries {
            if let Some(index) = flat
                .iter()
                .position(|(r, g, _, _)| *r == boundary.run_ix && *g == boundary.glyph_ix)
            {
                starts.push(index);
            }
        }
        starts.push(flat.len());
        for (soft_index, pair) in starts.windows(2).enumerate() {
            let start_x = if pair[0] == 0 {
                px(0.)
            } else {
                flat[pair[0]].3.position.x
            };
            let end_x = flat
                .get(pair[1])
                .map_or(shaped.width, |glyph| glyph.3.position.x);
            let width = end_x - start_x;
            let left = match style.text_align {
                TextAlign::Left => bounds.origin.x,
                TextAlign::Center => bounds.origin.x + (bounds.size.width - width) / 2.,
                TextAlign::Right => bounds.origin.x + bounds.size.width - width,
            };
            let line_top = top + line_height * soft_index;
            let baseline =
                line_top + (line_height - shaped.ascent - shaped.descent) / 2. + shaped.ascent;
            let line_bounds = Bounds::new(point(left, line_top), size(width, line_height));
            let line_index = lines.len();
            let byte_start = flat.get(pair[0]).map_or(0, |glyph| glyph.3.index);
            let byte_end = flat
                .get(pair[1])
                .map_or(hard_line.len(), |glyph| glyph.3.index);
            lines.push(json!({"bounds":rect(line_bounds),
                "clipped":rect(line_bounds.intersect(&mask)),"baselineY":f32::from(baseline),
                "byteStart":hard_start+byte_start,"byteEnd":hard_start+byte_end,
                "text":hard_line.get(byte_start..byte_end)}));
            for (run_index, glyph_index, font_id, glyph) in &flat[pair[0]..pair[1]] {
                total_glyphs += 1;
                if glyphs.len() >= MAX_GLYPHS {
                    continue;
                }
                let origin = point(left + glyph.position.x - start_x, baseline);
                let character = hard_line
                    .get(glyph.index..)
                    .and_then(|tail| tail.chars().next());
                let ink = character
                    .and_then(|character| {
                        cx.text_system()
                            .typographic_bounds(*font_id, shaped.font_size, character)
                            .ok()
                    })
                    .map(|ink| {
                        Bounds::new(
                            point(
                                origin.x + ink.origin.x,
                                origin.y - ink.origin.y - ink.size.height,
                            ),
                            ink.size,
                        )
                    });
                let cluster = clusters.and_then(|items| {
                    items.iter().find(|cluster| {
                        cluster.run_index == *run_index && cluster.glyph_range.contains(glyph_index)
                    })
                });
                let raw_start_scalar = hard_line
                    .get(..glyph.index)
                    .map(|prefix| text[..hard_start].chars().count() + prefix.chars().count());
                glyphs.push(json!({"line":line_index,"hardLine":hard_line_index,
                    "run":run_index,"glyph":glyph_index,"rawHardLineByteIndex":glyph.index,
                    "rawStartScalarOrdinal":raw_start_scalar,
                    "byteIndex":hard_start+glyph.index,
                    "attributedByteRange":cluster.map(|cluster|[hard_start+cluster.byte_range.start,hard_start+cluster.byte_range.end]),
                    "attribution":if cluster.is_some(){"checked-source-cluster"}else{"unknown: observed start only"},
                    "visibility":"unknown","glyphId":format!("{:?}",glyph.id),"fontId":format!("{font_id:?}"),
                    "baselineOrigin":{"x":f32::from(origin.x),"y":f32::from(origin.y)},
                    "emoji":glyph.is_emoji,"character":character.map(|ch|ch.to_string()),
                    "characterInkBounds":ink.map(rect),
                    "characterInkClipped":ink.map(|ink|rect(ink.intersect(&mask)))}));
            }
        }
        top += line_height * (wrapped.wrap_boundaries.len() + 1);
        hard_start += hard_line.len() + 1;
    }
    json!({"evidenceVersion":"rendered-family-a-v1","byteCoordinates":"UTF-8 of actual retained layout text, not requested or soft-wrapped text",
        "lineCount":lines.len(),"lines":lines,"glyphs":glyphs,"fonts":fonts,
        "sourceCoverage":source_coverage,"rangeVisibility":"unknown",
        "totalFontRuns":total_font_runs,"fontRunLimit":MAX_FONT_RUNS,"fontRunsOmitted":total_font_runs.saturating_sub(MAX_FONT_RUNS),
        "totalGlyphs":total_glyphs,"glyphLimit":MAX_GLYPHS,"glyphsOmitted":total_glyphs.saturating_sub(MAX_GLYPHS),
        "paintLayers":layers,"contentMask":rect(mask),
        "inkEvidence":"Character design metrics for the shaped run font. Ligatures, clusters, emoji raster bounds and exact raster ink remain unverified; these metrics are not a glyph-fit pass."})
}

pub(super) struct Text {
    text: StyledText,
    requested: SharedString,
    source: &'static std::panic::Location<'static>,
    style: TextStyle,
}
#[track_caller]
pub(super) fn text(value: impl Into<SharedString>) -> Text {
    let value = value.into();
    Text {
        text: StyledText::new(value.clone()),
        requested: value,
        source: std::panic::Location::caller(),
        style: TextStyle::default(),
    }
}
impl Text {
    pub(super) fn with_highlights(
        mut self,
        highlights: impl IntoIterator<Item = (std::ops::Range<usize>, HighlightStyle)>,
    ) -> Self {
        self.text = self.text.with_highlights(highlights);
        self
    }
    pub(super) fn layout(&self) -> &TextLayout {
        self.text.layout()
    }
}
impl IntoElement for Text {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}
impl Element for Text {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        Some(self.source)
    }
    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        self.style = window.text_style();
        self.text.request_layout(id, inspector, window, cx)
    }
    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.text.prepaint(id, inspector, bounds, state, window, cx)
    }
    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut (),
        prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.text
            .paint(id, inspector, bounds, state, prepaint, window, cx);
        if !enabled() {
            return;
        }
        let size = self.style.font_size.to_pixels(window.rem_size());
        let layout = self.text.layout();
        let shaping = shaped_text_evidence(layout, &self.style, window, cx);
        record(
            json!({"category":"text","text":layout.text(),"requestedText":self.requested.as_ref(),"wrappedText":layout.wrapped_text(),
            "shaping":shaping,
            "source":format!("{}:{}", self.source.file(), self.source.line()),
            "fontFamily":self.style.font_family.as_ref(),"fontSize":f32::from(size),
            "fontWeight":self.style.font_weight.0,"lineHeight":f32::from(layout.line_height())}),
            bounds,
            window,
        );
    }
}

pub(super) struct Icon {
    svg: Svg,
    name: String,
    size: f32,
    color: u32,
}
pub(super) fn icon(name: &str, size: f32, color: u32) -> Icon {
    Icon {
        svg: svg()
            .path(SharedString::from(format!("icons/{name}.svg")))
            .size(px(size))
            .text_color(rgb(color)),
        name: name.into(),
        size,
        color,
    }
}
impl Icon {
    pub(super) fn with_transformation(mut self, transformation: Transformation) -> Self {
        self.svg = self.svg.with_transformation(transformation);
        self
    }
}
impl Styled for Icon {
    fn style(&mut self) -> &mut StyleRefinement {
        self.svg.style()
    }
}
impl IntoElement for Icon {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}
impl Element for Icon {
    type RequestLayoutState = <Svg as Element>::RequestLayoutState;
    type PrepaintState = <Svg as Element>::PrepaintState;
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.svg.request_layout(id, inspector, window, cx)
    }
    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.svg.prepaint(id, inspector, bounds, state, window, cx)
    }
    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.svg
            .paint(id, inspector, bounds, state, prepaint, window, cx);
        if !enabled() {
            return;
        }
        record(
            json!({"category":"icon","name":self.name,"size":self.size,"color":self.color}),
            bounds,
            window,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{FRAME, Frame, key, native_test_frame};
    use gpui::{Keystroke, Modifiers};
    use serde_json::json;
    use std::path::PathBuf;

    #[test]
    fn native_key_down_receipt_outlives_history_and_frames() {
        FRAME.with_borrow_mut(|frame| {
            *frame = Frame {
                state: json!({}),
                ..Default::default()
            };
        });
        let output = PathBuf::from("unused-native-key-down-receipt.json");
        native_test_frame(output.clone(), json!({"frameId":1}));
        let first = Keystroke {
            key: "down".into(),
            modifiers: Modifiers::default(),
            key_char: None,
        };
        let focus = Some("number/dsp/agc2/fixedGainDb".to_owned());
        for _ in 0..64 {
            key("Down", &first, focus.clone());
        }
        let history = FRAME.with_borrow(|frame| frame.key_events.clone());
        assert_eq!(history.len(), 64);
        let latest = Keystroke {
            key: ".".into(),
            modifiers: Modifiers {
                control: true,
                shift: true,
                alt: true,
                platform: true,
                ..Default::default()
            },
            key_char: None,
        };
        key("Down", &latest, focus.clone());
        key("Up", &first, Some("different-focus".into()));
        // Exercise begin's state replacement before the existing native publisher restores it.
        FRAME.with_borrow_mut(|frame| frame.state = json!({"ordinaryFrame":true}));
        native_test_frame(output.clone(), json!({"frameId":2}));
        let receipt = FRAME.with_borrow(|frame| {
            assert_eq!(frame.key_events, history);
            frame.state["nativeWidgetTest"]["keyDownReceipt"].clone()
        });
        assert_eq!(
            receipt,
            json!({"sequence":65,"key":".","focus":focus,
                "control":true,"shift":true,"alt":true,"platform":true})
        );
        native_test_frame(output.clone(), json!({"frameId":3,"focus":focus}));
        let before = FRAME.with_borrow(|frame| {
            assert_eq!(frame.native_key_down_sequence, 65);
            assert_eq!(frame.state["nativeWidgetTest"]["keyDownReceipt"], receipt);
            json!({"keyEvents":frame.key_events,"state":frame.state})
        });
        key(
            "Down",
            &Keystroke {
                key: ".".into(),
                ..first
            },
            focus.clone(),
        );
        native_test_frame(output, json!({"frameId":4,"focus":focus}));
        FRAME.with_borrow(|frame| {
            assert_eq!(frame.native_key_down_sequence, 66);
            assert_eq!(frame.key_events, history);
            println!(
                "ACTUAL_CAPTURE_AFTER_CAP {}",
                json!({"before":before,"after":{"keyEvents":frame.key_events,"state":frame.state}})
            );
        });
        FRAME.with_borrow_mut(|frame| *frame = Frame::default());
    }

    #[test]
    fn ordinary_fixture_does_not_record_or_export_native_key_down_receipt() {
        FRAME.with_borrow_mut(|frame| {
            *frame = Frame {
                output: Some(PathBuf::from("unused-ordinary-key-down-receipt.json")),
                state: json!({"ordinaryFixture":true}),
                ..Default::default()
            };
        });
        let captured = Keystroke {
            key: ".".into(),
            modifiers: Modifiers::default(),
            key_char: None,
        };
        key("Down", &captured, Some("ordinary-control".into()));
        key("Up", &captured, Some("ordinary-control".into()));
        FRAME.with_borrow(|frame| {
            assert_eq!(frame.key_events.len(), 2);
            assert_eq!(frame.native_key_down_sequence, 0);
            assert!(frame.native_key_down_receipt.is_null());
            assert_eq!(frame.state, json!({"ordinaryFixture":true}));
        });
        FRAME.with_borrow_mut(|frame| *frame = Frame::default());
    }
}
