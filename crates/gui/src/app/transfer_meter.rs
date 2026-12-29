//! Each transfer attempt owns its own meter. Replacing a row drops its
//! subscription. Neither a late write nor a failed CDN retry can update a
//! different attempt. Only this small view redraws on progress.
use gpui::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
    Task, WeakEntity, Window, div, prelude::FluentBuilder as _,
};
use gpui_component::{ActiveTheme as _, progress::ProgressCircle};
use wacore::time::Instant;

use crate::{
    components::{message_bubble::format_bytes, parts},
    session::ByteSender,
    theme::ActiveProductTheme as _,
    utils::format_size,
};

#[derive(Default)]
struct Readout {
    attempt: u32,
    bytes: u64,
    first: Option<(u64, u64)>,
    rate: Option<u64>,
}

impl Readout {
    fn update(&mut self, attempt: u32, bytes: u64, elapsed_ms: u64) -> bool {
        if attempt < self.attempt || (attempt == self.attempt && bytes <= self.bytes) {
            return false;
        }
        if attempt != self.attempt {
            *self = Self {
                attempt,
                ..Self::default()
            };
        }
        self.bytes = bytes;
        let (base, start) = *self.first.get_or_insert((bytes, elapsed_ms));
        let elapsed = elapsed_ms.saturating_sub(start);
        if elapsed >= 1000 {
            let rate = bytes.saturating_sub(base).saturating_mul(1000) / elapsed;
            self.rate = (rate > 0).then_some(rate);
        }
        true
    }

    fn percent(&self, total: u64) -> Option<u8> {
        (self.bytes > 0 && self.bytes <= total)
            .then(|| ((u128::from(self.bytes) * 100) / u128::from(total)) as u8)
    }

    fn label(&self, total: u64) -> String {
        let mut text = format_size(self.bytes);
        if let Some(percent) = self.percent(total) {
            text = format!("{percent}%  {text} / {}", format_size(total));
        }
        if let Some(rate) = self.rate
            && self.bytes != total
        {
            text.push_str(&format!(" · {}/s", format_size(rate)));
            if total > self.bytes {
                let seconds = (total - self.bytes).div_ceil(rate);
                text.push_str(&format!(" · ~{}:{:02}", seconds / 60, seconds % 60));
            }
        }
        text
    }
}

/// The same transfer in two places: a ring over a page, and how much of the
/// file has moved in the line under it. Each redraws alone.
#[derive(Clone)]
pub(crate) struct MeterParts {
    pub ring: Entity<MeterPart>,
    pub amount: Entity<MeterPart>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Ring,
    Amount,
}

pub(crate) struct MeterPart {
    meter: WeakEntity<Meter>,
    part: Part,
    _observed: gpui::Subscription,
}

impl MeterPart {
    fn new(meter: &Entity<Meter>, part: Part, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| Self {
            meter: meter.downgrade(),
            part,
            _observed: cx.observe(meter, |_, _, cx| cx.notify()),
        })
    }
}

impl Render for MeterPart {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let metrics = cx.product().metrics;
        let Some(meter) = self.meter.upgrade() else {
            return div();
        };
        let meter = meter.read(cx);
        match self.part {
            Part::Ring => {
                let size = metrics.file_ring();
                div().size(size).child(meter.ring(size, cx))
            }
            Part::Amount => {
                let (bytes, total) = (meter.readout.bytes, meter.total);
                let amount = if meter.readout.percent(total).is_some() {
                    moved_of(bytes, total)
                } else if bytes > 0 {
                    format_bytes(bytes).unwrap_or_default()
                } else {
                    crate::tr!(Downloading).to_owned()
                };
                div().truncate().child(amount)
            }
        }
    }
}

/// "0.8 of 1.3 MB": the unit is said once when both have it.
fn moved_of(bytes: u64, total: u64) -> String {
    let size = |bytes| format_bytes(bytes).unwrap_or_default();
    let (moved, all) = (size(bytes), size(total));
    let moved = match (moved.split_once(' '), all.split_once(' ')) {
        (Some((number, unit)), Some((_, same))) if unit == same => number.to_owned(),
        _ => moved,
    };
    crate::tr!(transferred_of, moved, all).to_string()
}

pub(super) struct Meter {
    total: u64,
    readout: Readout,
    parts: Option<MeterParts>,
    _subscription: Task<()>,
}

impl Meter {
    pub(super) fn subscribe(total: u64, cx: &mut App) -> (Entity<Self>, ByteSender) {
        let (tx, mut rx) = tokio::sync::watch::channel((0, 0));
        let entity = cx.new(|cx: &mut Context<Self>| {
            let start = Instant::now();
            let task = cx.spawn(async move |entity: WeakEntity<Self>, cx| {
                while rx.changed().await.is_ok() {
                    let (attempt, bytes) = *rx.borrow_and_update();
                    if entity
                        .update(cx, |this, cx| {
                            if this.readout.update(
                                attempt,
                                bytes,
                                start.elapsed().as_millis() as u64,
                            ) {
                                cx.notify();
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            });
            Self {
                total,
                readout: Readout::default(),
                parts: None,
                _subscription: task,
            }
        });
        let parts = MeterParts {
            ring: MeterPart::new(&entity, Part::Ring, cx),
            amount: MeterPart::new(&entity, Part::Amount, cx),
        };
        entity.update(cx, |meter, _| meter.parts = Some(parts));
        (entity, tx)
    }

    pub(super) fn parts(&self) -> Option<MeterParts> {
        self.parts.clone()
    }

    fn ring(&self, size: gpui::Pixels, cx: &App) -> gpui::AnyElement {
        let readout = &self.readout;
        let Some(percent) = readout.percent(self.total) else {
            return parts::transfer_ring_of("byte-activity".into(), size, parts::on_scrim(cx), cx);
        };
        // A different identity snaps a retry or reduced-motion update to
        // its current value, instead of animating backwards.
        let id = if cx.reduce_motion() || !crate::motion::continuous(crate::motion::level()) {
            ("bytes-discrete", usize::from(percent))
        } else {
            ("bytes", readout.attempt as usize)
        };
        ProgressCircle::new(id)
            .value(f32::from(percent))
            .accessibility_label(readout.label(self.total))
            .color(cx.theme().primary)
            .size(size)
            .into_any_element()
    }
}

impl Render for Meter {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let metrics = cx.product().metrics;
        let readout = &self.readout;
        let label = readout.label(self.total);
        let ring = if readout.percent(self.total).is_some() {
            self.ring(metrics.text_body(), cx)
        } else {
            parts::transfer_ring("byte-activity".into(), cx)
        };
        div()
            .flex()
            .items_center()
            .gap(metrics.space_xs())
            .min_w_0()
            .text_size(metrics.text_small())
            .font_features(parts::tabular())
            .child(ring)
            .when(readout.bytes > 0, |el| {
                el.child(div().min_w_0().truncate().child(label))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_amount_names_its_unit_once() {
        assert_eq!(moved_of(838_861, 1_363_149), "819 KB of 1.3 MB");
        assert_eq!(moved_of(3 << 20, 8 << 20), "3.0 of 8.0 MB");
    }

    #[test]
    fn progress_rejects_stale_samples_and_never_invents_a_total() {
        let mut r = Readout::default();
        assert_eq!(r.percent(0), None);
        assert!(r.update(0, 100, 20));
        assert_eq!(r.percent(0), None);
        assert_eq!(r.percent(99), None);
        assert_eq!(r.percent(500), Some(20));
        assert!(r.update(0, 300, 1020));
        assert_eq!(r.rate, Some(200));
        assert!(r.label(500).contains("~0:01"));
        assert!(!r.update(0, 299, 1100));
        assert!(r.update(1, 50, 1200));
        assert_eq!(r.rate, None);
        assert!(!r.update(0, 500, 1300));
        assert_eq!(r.percent(500), Some(10));
        assert!(r.update(1, 500, 2000));
        assert_eq!(r.percent(500), Some(100));
        assert!(r.update(2, 0, 2200));
        assert_eq!(r.percent(500), None);
    }
}
