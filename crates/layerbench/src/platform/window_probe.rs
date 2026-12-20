//! Geometry, checks and report data for Suite 08's Win32 probe.

use super::CheckRecorder;
use crate::json::JsonValue;
use crate::math::Mat4;
use crate::scene::{CameraParams, build_frame_constants};

type Size = (u32, u32);
type Position = (i32, i32);
const INITIAL: Size = (1280, 720);
const RESIZE_SEQUENCE: [Size; 5] = [INITIAL, (960, 540), (640, 360), (1920, 1080), INITIAL];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn size(self) -> Result<Size, String> {
        let w = i64::from(self.right) - i64::from(self.left);
        let h = i64::from(self.bottom) - i64::from(self.top);
        match (i32::try_from(w), i32::try_from(h)) {
            (Ok(w), Ok(h)) if w >= 0 && h >= 0 => Ok((w as u32, h as u32)),
            _ => Err(format!("Invalid rectangle: {self:?}")),
        }
    }

    fn contains(self, inner: Self) -> bool {
        inner.left >= self.left
            && inner.top >= self.top
            && inner.right <= self.right
            && inner.bottom <= self.bottom
    }

    pub fn frame_size(self, client: Self) -> Result<Size, String> {
        let (w, h) = self.size()?;
        let (cw, ch) = client.size()?;
        if cw == 0 || ch == 0 || !self.contains(client) {
            return Err(format!(
                "Invalid frame geometry: window={self:?}, client={client:?}"
            ));
        }
        Ok((w - cw, h - ch))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Placement {
    pub position: Position,
    pub outer: Size,
    client: Size,
}

fn fit(requested: Size, area: Rect, frame: Size, current: Position) -> Result<Placement, String> {
    let (w, h) = area.size()?;
    if requested.0 == 0 || requested.1 == 0 || w <= frame.0 || h <= frame.1 {
        return Err(format!(
            "Cannot fit client {requested:?} and frame {frame:?} in {area:?}"
        ));
    }

    let client = (requested.0.min(w - frame.0), requested.1.min(h - frame.1));
    let outer = (client.0 + frame.0, client.1 + frame.1);
    // The validated work area spans at most i32::MAX on each axis.
    let x = current.0.clamp(area.left, area.right - outer.0 as i32);
    let y = current.1.clamp(area.top, area.bottom - outer.1 as i32);
    Ok(Placement {
        position: (x, y),
        outer,
        client,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DpiMode {
    PerMonitorV2,
    PerMonitorV1,
    Inherited,
}

pub(super) struct DpiScope<T> {
    pub mode: DpiMode,
    pub notes: Vec<String>,
    previous: Option<T>,
}

impl<T: Copy> DpiScope<T> {
    pub fn enter(set: Option<impl FnMut(DpiMode) -> Result<T, String>>) -> Self {
        let mut scope = Self {
            mode: DpiMode::Inherited,
            notes: Vec::new(),
            previous: None,
        };
        if let Some(mut set) = set {
            for mode in [DpiMode::PerMonitorV2, DpiMode::PerMonitorV1] {
                match set(mode) {
                    Ok(previous) => {
                        scope.mode = mode;
                        scope.previous = Some(previous);
                        break;
                    }
                    Err(error) => scope.notes.push(error),
                }
            }
        } else {
            scope
                .notes
                .push("SetThreadDpiAwarenessContext unavailable".into());
        }
        scope
    }

    pub fn restore(&mut self, set: impl FnOnce(T) -> Result<(), String>) -> Result<(), String> {
        if let Some(previous) = self.previous {
            set(previous)?;
            self.previous = None;
        }
        Ok(())
    }

    pub fn add_to_report(&self, report: &mut JsonValue) {
        let mode = match self.mode {
            DpiMode::PerMonitorV2 => "per_monitor_v2",
            DpiMode::PerMonitorV1 => "per_monitor_v1",
            DpiMode::Inherited => "inherited",
        };
        report.push_field("dpi_context", mode.into());
        report.push_field(
            "units",
            if self.mode == DpiMode::Inherited {
                "thread_pixels"
            } else {
                "physical_pixels"
            }
            .into(),
        );
        report.push_field(
            "dpi_context_notes",
            JsonValue::Array(self.notes.iter().cloned().map(JsonValue::from).collect()),
        );
    }
}

fn optional<T>(value: Option<T>, encode: impl FnOnce(T) -> JsonValue) -> JsonValue {
    value.map_or(JsonValue::Null, encode)
}

fn pair(x: impl Into<JsonValue>, y: impl Into<JsonValue>) -> JsonValue {
    JsonValue::Array(vec![x.into(), y.into()])
}

fn size_json((w, h): Size) -> JsonValue {
    pair(w, h)
}

fn rect_json(rect: Rect) -> JsonValue {
    JsonValue::Array(
        [rect.left, rect.top, rect.right, rect.bottom]
            .into_iter()
            .map(|v| i64::from(v).into())
            .collect(),
    )
}

#[derive(Default)]
pub(super) struct Geometry {
    pub dpi: Option<u32>,
    pub work_area: Option<Rect>,
    pub frame: Option<Size>,
    pub frame_source: Option<&'static str>,
    pub fallback_notes: Vec<String>,
}

impl Geometry {
    pub fn frame(
        &mut self,
        mode: DpiMode,
        adjusted: Option<impl FnOnce(u32) -> Result<Size, String>>,
        actual: impl FnOnce() -> Result<Size, String>,
    ) -> Result<(), String> {
        let frame = match (mode, adjusted, self.dpi) {
            (DpiMode::PerMonitorV2, Some(adjust), Some(dpi)) => {
                self.frame_source = Some("AdjustWindowRectExForDpi");
                adjust(dpi)?
            }
            (mode, adjusted, dpi) => {
                if mode != DpiMode::PerMonitorV2 {
                    self.fallback_notes
                        .push("Frame may use inherited non-client metrics".into());
                }
                if adjusted.is_none() {
                    self.fallback_notes
                        .push("AdjustWindowRectExForDpi unavailable".into());
                }
                if dpi.is_none() {
                    self.fallback_notes
                        .push("GetDpiForWindow unavailable".into());
                }
                self.frame_source = Some("GetWindowInfo");
                actual()?
            }
        };
        self.frame = Some(frame);
        Ok(())
    }
}

struct Sample {
    requested: Size,
    geometry: Geometry,
    placement: Option<Placement>,
    measured: Option<Size>,
    measured_outer: Option<Rect>,
}

impl Sample {
    fn new(requested: Size) -> Self {
        Self {
            requested,
            geometry: Geometry::default(),
            placement: None,
            measured: None,
            measured_outer: None,
        }
    }

    fn plan(&mut self, probe: &impl Probe) -> Result<Placement, String> {
        let current = probe.geometry(&mut self.geometry)?;
        let area = self
            .geometry
            .work_area
            .ok_or("Window work area unavailable")?;
        let frame = self.geometry.frame.ok_or("Window frame unavailable")?;
        let plan = fit(self.requested, area, frame, current)?;
        self.placement = Some(plan);
        Ok(plan)
    }

    fn measure(&mut self, probe: &impl Probe) -> Result<(), String> {
        self.measured = Some(probe.client_size()?);
        self.measured_outer = Some(probe.window_rect()?);
        Ok(())
    }

    fn verify(&self) -> Result<(), String> {
        let expected = self.placement.map(|p| p.client);
        if self.measured != expected || self.measured.is_none() {
            return Err(format!(
                "client size mismatch (requested={:?}, calculated={expected:?}, measured={:?})",
                self.requested, self.measured
            ));
        }
        if let (Some(area), Some(outer)) = (self.geometry.work_area, self.measured_outer)
            && !area.contains(outer)
        {
            return Err(format!("window {outer:?} outside work area {area:?}"));
        }
        Ok(())
    }

    fn clamped(&self) -> Option<bool> {
        self.placement.map(|p| p.client != self.requested)
    }

    fn json(&self, error: Option<&str>) -> JsonValue {
        let mut result = JsonValue::object();
        result.push_field("dpi", optional(self.geometry.dpi, JsonValue::from));
        result.push_field("work_area", optional(self.geometry.work_area, rect_json));
        result.push_field("frame", optional(self.geometry.frame, size_json));
        result.push_field(
            "frame_source",
            optional(self.geometry.frame_source, JsonValue::from),
        );
        result.push_field(
            "fallback_notes",
            JsonValue::Array(
                self.geometry
                    .fallback_notes
                    .iter()
                    .cloned()
                    .map(JsonValue::from)
                    .collect(),
            ),
        );
        result.push_field("requested_client", size_json(self.requested));
        result.push_field(
            "calculated_client",
            optional(self.placement.map(|p| p.client), size_json),
        );
        result.push_field("measured_client", optional(self.measured, size_json));
        result.push_field("clamped", optional(self.clamped(), JsonValue::from));
        result.push_field(
            "calculated_position",
            optional(self.placement.map(|p| p.position), |(x, y)| {
                pair(i64::from(x), i64::from(y))
            }),
        );
        result.push_field("measured_outer", optional(self.measured_outer, rect_json));
        result.push_field("error", optional(error, JsonValue::from));
        result
    }
}

pub(super) enum Show {
    Normal,
    Minimize,
    Restore,
}

pub(super) trait Probe {
    fn create_hidden(&mut self) -> Result<(), String>;
    fn geometry(&self, geometry: &mut Geometry) -> Result<Position, String>;
    fn set_position(&self, placement: Placement) -> Result<(), String>;
    fn show(&self, action: Show);
    fn echo(&self) -> isize;
    fn visible(&self) -> bool;
    fn iconic(&self) -> bool;
    fn minimized_message(&self) -> bool;
    fn client_size(&self) -> Result<Size, String>;
    fn window_rect(&self) -> Result<Rect, String>;
    fn close(&mut self) -> Vec<String>;
    fn dpi_report(&self, report: &mut JsonValue);
}

pub(super) fn close_probe(
    destroy_window: impl FnOnce() -> Result<(), String>,
    unregister_class: impl FnOnce() -> Result<(), String>,
    restore_context: impl FnOnce() -> Result<(), String>,
) -> Vec<String> {
    [destroy_window(), unregister_class(), restore_context()]
        .into_iter()
        .filter_map(Result::err)
        .collect()
}

pub(super) fn record_checks(
    probe: &mut impl Probe,
    rec: &mut CheckRecorder,
    torture: bool,
) -> JsonValue {
    let mut report = JsonValue::object();
    let mut ready = false;
    rec.record(
        "win32_create_message_pump",
        "CreateWindowExW & Message Pump Responsiveness",
        || {
            let mut sample = Sample::new(INITIAL);
            let mut echo = None;
            let result = (|| {
                probe.create_hidden()?;
                probe.set_position(sample.plan(probe)?)?;
                probe.show(Show::Normal);
                ready = probe.visible() && !probe.iconic();
                if !ready {
                    return Err("Probe window failed to show in its normal state".into());
                }
                let response = probe.echo();
                echo = Some(response);
                sample.measure(probe)?;
                sample
                    .verify()
                    .map_err(|e| format!("Window init: {e}, echo=0x{response:x}"))?;
                if response != 0x1234 {
                    return Err(format!(
                        "Window init: WM_USER echo=0x{response:x}, expected 0x1234"
                    ));
                }
                Ok(format!(
                    "{:?} created, WM_USER echo=0x{response:x}",
                    sample.measured.unwrap_or_default()
                ))
            })();
            let mut json = sample.json(result.as_ref().err().map(String::as_str));
            json.push_field("echo", optional(echo.map(|e| e as i64), JsonValue::from));
            report.push_field("create", json);
            result
        },
    );

    rec.record(
        "win32_minimized_0x0_survival",
        "0x0 Minimized Window Survival (0 Div-By-Zero)",
        || {
            let mut sample = Sample::new(INITIAL);
            let mut minimized = None;
            let mut iconic = None;
            let mut minimized_message = None;
            let mut finite = None;
            let mut restored_iconic = None;
            let mut restored_visible = None;
            let result = (|| {
                if !ready {
                    return Err("Probe window unavailable after creation".into());
                }
                sample.plan(probe)?;
                probe.show(Show::Minimize);
                let min_size = probe.client_size();
                iconic = Some(probe.iconic());
                minimized_message = Some(probe.minimized_message());
                if let Ok((w, h)) = min_size {
                    minimized = Some((w, h));
                    let fc = build_frame_constants(w, h, &CameraParams::default(), Mat4::IDENTITY);
                    finite = Some(
                        fc.view_proj.iter().all(|v| v.is_finite())
                            && fc.render_params.iter().all(|v| v.is_finite()),
                    );
                }
                // Restore even if the minimized measurement failed.
                probe.show(Show::Restore);
                restored_iconic = Some(probe.iconic());
                restored_visible = Some(probe.visible());
                match (min_size, sample.measure(probe)) {
                    (Err(minimized), Err(restored)) => {
                        return Err(format!(
                            "Measuring minimized window: {minimized}. Measuring restored window: {restored}"
                        ));
                    }
                    (Err(error), Ok(())) => {
                        return Err(format!("Measuring minimized window: {error}"));
                    }
                    (Ok(_), Err(error)) => {
                        return Err(format!("Measuring restored window: {error}"));
                    }
                    (Ok(_), Ok(())) => {}
                }
                if restored_visible == Some(false) {
                    return Err("Window restore: window is hidden".into());
                }
                sample.verify().map_err(|error| format!("Window restore: {error}"))?;
                if (iconic != Some(true) && minimized != Some((0, 0)))
                    || finite != Some(true)
                    || restored_iconic != Some(false)
                {
                    return Err(format!(
                        "Minimized survival issue: min={minimized:?}, iconic={iconic:?}, finite={finite:?}, restored iconic={restored_iconic:?}"
                    ));
                }
                Ok(format!(
                    "min={:?} (iconic={}, wm_size_0x0={}) -> restored {:?}",
                    minimized.unwrap_or_default(),
                    iconic.unwrap_or_default(),
                    minimized_message.unwrap_or_default(),
                    sample.measured.unwrap_or_default()
                ))
            })();
            let mut json = sample.json(result.as_ref().err().map(String::as_str));
            json.push_field("minimized_client", optional(minimized, size_json));
            json.push_field("minimized_iconic", optional(iconic, JsonValue::from));
            json.push_field("wm_size_0x0", optional(minimized_message, JsonValue::from));
            json.push_field("finite", optional(finite, JsonValue::from));
            json.push_field("restored_iconic", optional(restored_iconic, JsonValue::from));
            json.push_field("restored_visible", optional(restored_visible, JsonValue::from));
            report.push_field("restore", json);
            result
        },
    );

    let mut resize_ok = false;
    rec.record(
        "win32_rapid_resize_storm",
        "Rapid Multi-Size Resize Storm",
        || {
            let mut steps = Vec::new();
            let mut clamped_steps = 0;
            let rounds: usize = if torture { 3 } else { 1 };
            let result = (|| {
                if !ready {
                    return Err("Probe window unavailable after creation".into());
                }
                if probe.iconic() || !probe.visible() {
                    return Err("Probe window unavailable after restore".into());
                }
                for round in 1..=rounds {
                    for (step, requested) in RESIZE_SEQUENCE.into_iter().enumerate() {
                        let mut sample = Sample::new(requested);
                        let result = (|| {
                            probe.set_position(sample.plan(probe)?)?;
                            sample.measure(probe)?;
                            if !probe.visible() || probe.iconic() {
                                return Err("Probe window left its normal state".into());
                            }
                            sample.verify()
                        })();
                        let result = result
                            .map_err(|e| format!("Resize round {round}, step {}: {e}", step + 1));
                        let mut json = sample.json(result.as_ref().err().map(String::as_str));
                        json.push_field("round", JsonValue::from(round));
                        json.push_field("step", JsonValue::from(step + 1));
                        steps.push(json);
                        result?;
                        clamped_steps += usize::from(sample.clamped() == Some(true));
                    }
                }
                Ok(format!(
                    "{} resize steps verified ({clamped_steps} clamped)",
                    steps.len()
                ))
            })();
            let cleanup = probe.close();
            probe.dpi_report(&mut report);
            report.push_field("resize_steps", JsonValue::Array(steps));
            let result = if cleanup.is_empty() {
                result
            } else {
                let cleanup = cleanup.join("; ");
                Err(match result {
                    Ok(_) => cleanup,
                    Err(error) => format!("{error}; {cleanup}"),
                })
            };
            resize_ok = result.is_ok();
            report.push_field(
                "resize_error",
                optional(result.as_ref().err().map(String::as_str), JsonValue::from),
            );
            report.push_field(
                "cleanup_errors",
                JsonValue::Array(cleanup.into_iter().map(JsonValue::from).collect()),
            );
            result
        },
    );

    let mut details = JsonValue::object();
    details.push_field("window_resize_ok", JsonValue::from(resize_ok));
    details.push_field("window_probe", report);
    details
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> Rect {
        Rect {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn fit_clamps_each_axis_and_keeps_the_entire_window_in_signed_work_area() {
        let area = rect(-1290, 60, -90, 760);
        let frame = (16, 40);
        let cases = [
            ((1184, 660), (1184, 660), (-1290, 60)),
            ((1185, 660), (1184, 660), (-1290, 60)),
            ((1184, 661), (1184, 660), (-1290, 60)),
            ((1280, 720), (1184, 660), (-1290, 60)),
            ((960, 720), (960, 660), (-1066, 60)),
            ((640, 360), (640, 360), (-746, 360)),
        ];
        for (request, expected, position) in cases {
            let placement = fit(request, area, frame, (-100, 750)).unwrap();
            assert_eq!(placement.client, expected);
            assert_eq!(placement.position, position);
        }
        let placement = fit((640, 360), area, frame, (-1100, 110)).unwrap();
        assert_eq!(placement.position, (-1100, 110));
        assert_eq!(placement.outer, (656, 400));
    }

    #[test]
    fn invalid_geometry_is_distinct_from_a_valid_zero_client_measurement() {
        assert_eq!(Rect::default().size().unwrap(), (0, 0));
        assert!(rect(5, 0, 4, 40).size().is_err());
        assert!(rect(i32::MIN, 0, i32::MAX, 700).size().is_err());
        assert!(fit(INITIAL, rect(0, 0, 16, 900), (16, 40), (0, 0)).is_err());
        assert!(fit(INITIAL, rect(0, 0, 1000, 40), (16, 40), (0, 0)).is_err());
        assert!(fit((0, 800), rect(0, 0, 1000, 900), (16, 40), (0, 0)).is_err());
        assert!(rect(0, 0, 1000, 900).frame_size(Rect::default()).is_err());
        assert!(
            rect(0, 0, 1000, 900)
                .frame_size(rect(-1, 0, 700, 500))
                .is_err()
        );
    }

    #[test]
    fn dpi_specific_frame_is_used_once_and_fallback_uses_measured_frame_extent() {
        let adjust = |dpi| match dpi {
            96 => Ok((16, 40)),
            144 => Ok((24, 60)),
            _ => panic!("unexpected DPI"),
        };
        let area = rect(-1700, -40, -500, 660);
        for (dpi, expected) in [(96, (1184, 660)), (144, (1176, 640))] {
            let mut geometry = Geometry {
                dpi: Some(dpi),
                ..Default::default()
            };
            geometry
                .frame(DpiMode::PerMonitorV2, Some(adjust), || {
                    panic!("unexpected fallback")
                })
                .unwrap();
            assert_eq!(geometry.frame_source, Some("AdjustWindowRectExForDpi"));
            assert_eq!(
                fit(INITIAL, area, geometry.frame.unwrap(), (-1700, -40))
                    .unwrap()
                    .client,
                expected
            );
        }

        let actual = || rect(0, 10, 300, 410).frame_size(rect(8, 42, 292, 402));
        let mut v1 = Geometry {
            dpi: Some(144),
            ..Default::default()
        };
        v1.frame(DpiMode::PerMonitorV1, Some(adjust), actual)
            .unwrap();
        assert_eq!(v1.frame, Some((16, 40)));
        assert_eq!(v1.frame_source, Some("GetWindowInfo"));

        let mut legacy = Geometry::default();
        legacy
            .frame(
                DpiMode::Inherited,
                None::<fn(u32) -> Result<Size, String>>,
                actual,
            )
            .unwrap();
        assert_eq!(legacy.frame, Some((16, 40)));
        assert!(legacy.dpi.is_none());
        assert!(
            legacy
                .fallback_notes
                .iter()
                .any(|note| note.contains("GetDpiForWindow unavailable"))
        );
        assert!(
            legacy
                .fallback_notes
                .iter()
                .any(|note| note.contains("AdjustWindowRectExForDpi unavailable"))
        );

        let mut failed = Geometry {
            dpi: Some(144),
            ..Default::default()
        };
        assert_eq!(
            failed.frame(
                DpiMode::PerMonitorV2,
                Some(|_| Err("adjustment failed".into())),
                || panic!("failed API was ignored")
            ),
            Err("adjustment failed".into())
        );
        assert_eq!(failed.frame, None);
    }

    #[test]
    fn dpi_scope_preserves_the_original_token_and_reports_missing_or_failed_apis() {
        let mut tried = Vec::new();
        let mut scope = DpiScope::enter(Some(|mode| {
            tried.push(mode);
            match mode {
                DpiMode::PerMonitorV2 => Err("unsupported v2".into()),
                _ => Ok(71),
            }
        }));
        assert_eq!(tried, [DpiMode::PerMonitorV2, DpiMode::PerMonitorV1]);
        assert_eq!(scope.mode, DpiMode::PerMonitorV1);
        assert_eq!(scope.notes, ["unsupported v2"]);
        assert!(scope.restore(|_| Err("restore failed".into())).is_err());
        scope
            .restore(|previous| {
                assert_eq!(previous, 71);
                Ok(())
            })
            .unwrap();
        scope.restore(|_| panic!("token must be consumed")).unwrap();

        let mut missing = DpiScope::enter(None::<fn(DpiMode) -> Result<usize, String>>);
        assert_eq!(missing.mode, DpiMode::Inherited);
        assert_eq!(missing.notes, ["SetThreadDpiAwarenessContext unavailable"]);
        missing
            .restore(|_| panic!("the context did not change"))
            .unwrap();

        let rejected = DpiScope::enter(Some(|_| Err::<usize, _>("setter rejected context".into())));
        assert_eq!(rejected.mode, DpiMode::Inherited);
        assert_eq!(rejected.notes.len(), 2);

        let mut v2 = DpiScope::enter(Some(|mode| {
            assert_eq!(mode, DpiMode::PerMonitorV2);
            Ok(44)
        }));
        assert_eq!(v2.mode, DpiMode::PerMonitorV2);
        v2.restore(|original| {
            assert_eq!(original, 44);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn teardown_runs_in_order_and_reports_all_errors() {
        let order = RefCell::new(Vec::new());
        let errors = close_probe(
            || {
                order.borrow_mut().push("destroy");
                Err("destroy failed".into())
            },
            || {
                order.borrow_mut().push("unregister");
                Err("unregister failed".into())
            },
            || {
                order.borrow_mut().push("restore");
                Err("restore failed".into())
            },
        );
        assert_eq!(*order.borrow(), ["destroy", "unregister", "restore"]);
        assert_eq!(
            errors,
            ["destroy failed", "unregister failed", "restore failed"]
        );
    }

    struct Fake {
        area: Rect,
        placement: Cell<Option<Placement>>,
        position_calls: Cell<usize>,
        phase: Cell<&'static str>,
        cleanup_calls: usize,
        sizes: RefCell<Vec<Size>>,
        force_size: Option<Size>,
        wrong_step: Option<usize>,
        outside_step: Option<usize>,
        minimized_query_error: Option<&'static str>,
        restored_query_error: Option<&'static str>,
        bad_restore: bool,
        still_iconic: bool,
        hidden_after_restore: bool,
        echo: isize,
        failure: Option<&'static str>,
    }

    impl Fake {
        fn new(area: Rect) -> Self {
            Self {
                area,
                placement: Cell::new(None),
                position_calls: Cell::new(0),
                phase: Cell::new("hidden"),
                cleanup_calls: 0,
                sizes: RefCell::new(Vec::new()),
                force_size: None,
                wrong_step: None,
                outside_step: None,
                minimized_query_error: None,
                restored_query_error: None,
                bad_restore: false,
                still_iconic: false,
                hidden_after_restore: false,
                echo: 0x1234,
                failure: None,
            }
        }
    }

    impl Probe for Fake {
        fn create_hidden(&mut self) -> Result<(), String> {
            if self.failure == Some("CreateWindowExW") {
                return Err("CreateWindowExW failed".into());
            }
            Ok(())
        }
        fn geometry(&self, geometry: &mut Geometry) -> Result<Position, String> {
            geometry.dpi = Some(144);
            if self.failure == Some("GetMonitorInfoW") {
                return Err("GetMonitorInfoW failed".into());
            }
            geometry.work_area = Some(self.area);
            geometry.frame = Some((16, 40));
            geometry.frame_source = Some("AdjustWindowRectExForDpi");
            Ok((-110, 340))
        }
        fn set_position(&self, placement: Placement) -> Result<(), String> {
            let call = self.position_calls.get() + 1;
            self.position_calls.set(call);
            if call == 2 && self.failure == Some("SetWindowPos") {
                return Err("SetWindowPos failed".into());
            }
            self.placement.set(Some(placement));
            self.sizes.borrow_mut().push(placement.client);
            if self.phase.get() == "restore" {
                self.phase.set("resize");
            }
            Ok(())
        }
        fn show(&self, action: Show) {
            self.phase.set(match action {
                Show::Normal => "create",
                Show::Minimize => "minimize",
                Show::Restore => "restore",
            });
        }
        fn echo(&self) -> isize {
            self.echo
        }
        fn visible(&self) -> bool {
            self.phase.get() != "hidden"
                && !(self.phase.get() == "restore" && self.hidden_after_restore)
        }
        fn iconic(&self) -> bool {
            self.phase.get() == "minimize" || (self.phase.get() == "restore" && self.still_iconic)
        }
        fn minimized_message(&self) -> bool {
            self.phase.get() == "minimize"
        }
        fn client_size(&self) -> Result<Size, String> {
            if self.phase.get() == "minimize" {
                return self
                    .minimized_query_error
                    .map_or(Ok((0, 0)), |error| Err(error.into()));
            }
            if self.phase.get() == "restore"
                && let Some(error) = self.restored_query_error
            {
                return Err(error.into());
            }
            let expected = self.placement.get().unwrap().client;
            if (self.phase.get() == "restore" && self.bad_restore)
                || (self.phase.get() == "resize"
                    && self.wrong_step == Some(self.position_calls.get() - 1))
            {
                return Ok((expected.0 + 1, expected.1));
            }
            Ok(match self.force_size {
                Some(size) if self.position_calls.get() <= 2 => size,
                _ => expected,
            })
        }
        fn window_rect(&self) -> Result<Rect, String> {
            if self.failure == Some("GetWindowRect") {
                return Err("GetWindowRect failed".into());
            }
            let Placement {
                position: (x, y),
                outer: (w, h),
                ..
            } = self.placement.get().unwrap();
            let x = if self.failure == Some("outside")
                || (self.phase.get() == "resize"
                    && self.outside_step == Some(self.position_calls.get() - 1))
            {
                self.area.left - 1
            } else {
                x
            };
            Ok(rect(x, y, x + w as i32, y + h as i32))
        }
        fn close(&mut self) -> Vec<String> {
            self.cleanup_calls += 1;
            if self.failure == Some("restore context") {
                return vec!["context restore failed".into()];
            }
            Vec::new()
        }
        fn dpi_report(&self, report: &mut JsonValue) {
            DpiScope::enter(Some(|_| Ok(99))).add_to_report(report);
        }
    }

    const FULL: Rect = Rect {
        left: -1930,
        top: 60,
        right: -10,
        bottom: 1100,
    };
    // These synthetic coordinates leave 1083x593 before subtracting the 16x40 frame.
    const SMALL: Rect = Rect {
        left: -1100,
        top: 60,
        right: -17,
        bottom: 653,
    };

    fn check(mut probe: Fake, torture: bool) -> (Fake, CheckRecorder, JsonValue) {
        let mut rec = CheckRecorder::default();
        let details = record_checks(&mut probe, &mut rec, torture);
        assert_eq!(probe.cleanup_calls, 1);
        assert_eq!(
            rec.checks.iter().map(|check| check.id).collect::<Vec<_>>(),
            [
                "win32_create_message_pump",
                "win32_minimized_0x0_survival",
                "win32_rapid_resize_storm",
            ]
        );
        (probe, rec, details)
    }

    fn outcomes(rec: &CheckRecorder) -> Vec<bool> {
        rec.checks.iter().map(|check| check.passed).collect()
    }

    #[test]
    fn exact_fitted_client_size_is_required() {
        for (area, width, passed) in [
            (FULL, 1067, false),
            (SMALL, 1067, true),
            (SMALL, 1068, false),
        ] {
            let mut probe = Fake::new(area);
            // Evaluate this fixed input at creation, restore and resize step 1.
            probe.force_size = Some((width, 553));
            let (probe, rec, _) = check(probe, false);
            assert_eq!(outcomes(&rec), [passed; 3]);
            assert_eq!(
                probe.sizes.borrow()[0],
                if area == FULL {
                    (1280, 720)
                } else {
                    (1067, 553)
                }
            );
            if !passed {
                assert!(rec.checks[2].metric.contains("step 1"));
            }
        }
    }

    #[test]
    fn echo_restore_and_intermediate_resize_fail_independently() {
        let mut bad_echo = Fake::new(SMALL);
        bad_echo.echo = 0x1235;
        let (_, rec, _) = check(bad_echo, false);
        assert_eq!(outcomes(&rec), [false, true, true]);

        let mut bad_restore = Fake::new(SMALL);
        bad_restore.bad_restore = true;
        let (probe, rec, _) = check(bad_restore, false);
        assert_eq!(outcomes(&rec), [true, false, true]);
        assert_eq!(probe.position_calls.get(), 6);

        let mut iconic = Fake::new(SMALL);
        iconic.still_iconic = true;
        let (_, rec, _) = check(iconic, false);
        assert_eq!(outcomes(&rec), [true, false, false]);

        let mut resize = Fake::new(SMALL);
        resize.wrong_step = Some(3);
        let (probe, rec, _) = check(resize, true);
        assert_eq!(outcomes(&rec), [true, true, false]);
        assert!(
            rec.checks[2]
                .metric
                .starts_with("Resize round 1, step 3: client size mismatch")
        );
        assert_eq!(probe.position_calls.get(), 4);
    }

    #[test]
    fn hidden_restored_window_has_a_distinct_diagnostic() {
        let mut probe = Fake::new(SMALL);
        probe.hidden_after_restore = true;
        let (_, rec, details) = check(probe, false);
        assert_eq!(outcomes(&rec), [true, false, false]);
        assert_eq!(rec.checks[1].metric, "Window restore: window is hidden");
        let json = details.to_pretty_string();
        assert!(json.contains("\"error\": \"Window restore: window is hidden\""));
        assert!(json.contains("\"restored_iconic\": false"));
        assert!(json.contains("\"restored_visible\": false"));
    }

    #[test]
    fn resize_counts_verified_steps_when_every_request_clamps_to_the_same_size() {
        // A 644x362 work area with a 16x40 frame fits a 628x322 client.
        let (probe, rec, _) = check(Fake::new(rect(0, 0, 644, 362)), true);
        assert!(rec.all_passed());
        assert_eq!(probe.sizes.into_inner(), [(628, 322); 16]);
        assert_eq!(
            rec.checks[2].metric,
            "15 resize steps verified (15 clamped)"
        );
    }

    #[test]
    fn torture_checks_all_requested_steps_and_reports_signed_geometry() {
        let (probe, rec, details) = check(Fake::new(SMALL), true);
        assert!(rec.all_passed());
        assert_eq!(rec.checks[2].metric, "15 resize steps verified (9 clamped)");
        let expected = [
            (1067, 553),
            (960, 540),
            (640, 360),
            (1067, 553),
            (1067, 553),
        ];
        assert_eq!(
            *probe.sizes.borrow(),
            [
                &[(1067, 553)],
                expected.as_slice(),
                expected.as_slice(),
                expected.as_slice()
            ]
            .concat()
        );
        let json = details.to_pretty_string();
        assert!(json.contains("\"window_resize_ok\": true"));
        assert!(json.contains("\"dpi_context\": \"per_monitor_v2\""));
        assert!(json.contains("\"units\": \"physical_pixels\""));
        assert!(json.contains("\"dpi\": 144"));
        assert!(json.contains(
            "\"work_area\": [\n        -1100,\n        60,\n        -17,\n        653\n      ]"
        ));
        assert!(json.contains("\"requested_client\": [\n        1280,\n        720\n      ]"));
        assert!(json.contains("\"calculated_client\": [\n        1067,\n        553\n      ]"));
        assert!(json.contains("\"measured_client\": [\n        1067,\n        553\n      ]"));
        assert!(json.contains("\"minimized_client\": [\n        0,\n        0\n      ]"));
        assert!(json.contains("\"clamped\": true"));
        assert!(json.contains("\"clamped\": false"));
        assert_eq!(json.matches("\"step\": ").count(), 15);
        assert_eq!(json.matches("\"round\": 3").count(), 5);
    }

    #[test]
    fn exact_client_size_outside_work_area_reports_only_the_placement_failure() {
        let mut probe = Fake::new(SMALL);
        probe.outside_step = Some(9);
        let (_, rec, details) = check(probe, true);
        let metric = "Resize round 2, step 4: window Rect { left: -1101, top: 60, right: -18, bottom: 653 } outside work area Rect { left: -1100, top: 60, right: -17, bottom: 653 }";
        assert_eq!(outcomes(&rec), [true, true, false]);
        assert_eq!(rec.checks[2].metric, metric);
        let json = details.to_pretty_string();
        assert!(json.contains(&format!("\"error\": \"{metric}\"")));
        assert!(json.contains(&format!("\"resize_error\": \"{metric}\"")));
    }

    #[test]
    fn minimize_and_restore_query_errors_identify_the_phase_in_cli_and_json() {
        let minimized = "GetClientRect failed (Win32 error 1400)";
        let restored = "GetClientRect failed (Win32 error 6)";
        let cases = [
            (
                Some(minimized),
                None,
                format!("Measuring minimized window: {minimized}"),
            ),
            (
                None,
                Some(restored),
                format!("Measuring restored window: {restored}"),
            ),
            (
                Some(minimized),
                Some(restored),
                format!(
                    "Measuring minimized window: {minimized}. Measuring restored window: {restored}"
                ),
            ),
        ];
        for (minimized_error, restored_error, metric) in cases {
            let mut probe = Fake::new(SMALL);
            probe.minimized_query_error = minimized_error;
            probe.restored_query_error = restored_error;
            let (_, rec, details) = check(probe, false);
            assert_eq!(outcomes(&rec), [true, false, true]);
            assert_eq!(rec.checks[1].metric, metric);
            let json = details.to_pretty_string();
            assert!(json.contains(&format!("\"error\": \"{metric}\"")));
            assert!(json.contains("\"restored_visible\": true"));
            assert_eq!(
                json.contains("\"minimized_client\": null"),
                minimized_error.is_some()
            );
            assert_eq!(
                json.contains("\"measured_client\": null"),
                restored_error.is_some()
            );
        }
    }

    #[test]
    fn query_move_and_cleanup_failures_keep_diagnostics_and_never_accept_stale_measurements() {
        for (operation, expected) in [
            ("CreateWindowExW", [false, false, false]),
            ("GetMonitorInfoW", [false, false, false]),
            ("SetWindowPos", [true, true, false]),
            ("GetWindowRect", [false, false, false]),
            ("outside", [false, false, false]),
            ("restore context", [true, true, false]),
        ] {
            let mut probe = Fake::new(SMALL);
            probe.failure = Some(operation);
            let (_, rec, details) = check(probe, false);
            assert_eq!(outcomes(&rec), expected, "{operation}");
            let json = details.to_pretty_string();
            assert!(json.contains(if expected[2] {
                "\"window_resize_ok\": true"
            } else {
                "\"window_resize_ok\": false"
            }));
            match operation {
                "SetWindowPos" => {
                    assert!(json.contains("\"measured_client\": null"));
                    assert!(json.contains("Resize round 1, step 1: SetWindowPos failed"));
                }
                "GetMonitorInfoW" => {
                    assert!(json.contains("\"work_area\": null"));
                    assert!(json.contains("\"calculated_client\": null"));
                    assert!(json.contains("\"dpi\": 144"));
                }
                _ => {}
            }
        }
    }
}
