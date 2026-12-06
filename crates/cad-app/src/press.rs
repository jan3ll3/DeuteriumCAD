//! Clicks on widgets with real mouse input, for the rows of the browser.
//!
//! egui's `clicked()` ends a click after 0.8 s (a row held a moment longer
//! was not clicked at all), and the key state at the end of a frame has
//! already lost a Shift or Ctrl let go together with the button. [`clicked`]
//! follows the left button on a widget instead, by the rule the canvas
//! follows ([`crate::model_select::gesture`]): a press on the widget is a
//! click when the pointer stays within the drag threshold (egui's
//! `max_click_dist`, 6 points) of where it went down until the release,
//! however long the button is held, and the keys are those held at the
//! press, during it or at the release (the button events carry them).

/// The keys a click was made with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Keys {
    /// Shift was held.
    pub shift: bool,
    /// Ctrl (Command on macOS) was held.
    pub ctrl: bool,
}

impl Keys {
    fn add(&mut self, keys: egui::Modifiers) {
        self.shift |= keys.shift;
        self.ctrl |= keys.command;
    }

    /// Shift or Ctrl: the click extends the selection.
    pub fn extend(self) -> bool {
        self.shift || self.ctrl
    }
}

/// A press on a widget being followed: kept in egui's memory under the
/// widget's id from the press to the release.
#[derive(Clone, Copy, Debug)]
struct Press {
    /// Where the button went down, in points.
    origin: egui::Pos2,
    /// The pointer went further than the drag threshold from `origin`.
    moved: bool,
    /// The keys held at the press and since.
    keys: Keys,
}

/// Follows the left button on the widget of `r` (one that senses clicks,
/// not drags) and says whether it was clicked this frame, with the keys of
/// the click: in place of `r.clicked()`, called every frame the widget is
/// shown. Every pointer event of the frame counts, so a swing out and back
/// within one frame is no click, as egui has it.
pub fn clicked(r: &egui::Response) -> Option<Keys> {
    let ctx = &r.ctx;
    let id = r.id.with("deuteriumcad_press");
    let threshold = ctx.options(|o| o.input_options.max_click_dist);
    type Ev = (egui::Pos2, Option<(bool, egui::Modifiers)>);
    let (events, down, held, origin): (Vec<Ev>, bool, egui::Modifiers, Option<egui::Pos2>) = ctx
        .input(|i| {
            let events = i
                .events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::PointerMoved(p) => Some((*p, None)),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers,
                    } => Some((*pos, Some((*pressed, *modifiers)))),
                    _ => None,
                })
                .collect();
            (
                events,
                i.pointer.button_down(egui::PointerButton::Primary),
                i.modifiers,
                i.pointer.press_origin(),
            )
        });
    let stored: Option<Press> = ctx.data(|d| d.get_temp(id));
    let mut press = stored;
    // A press the widget did not see go down (it was not shown then) is
    // not the one being followed.
    let buttons = events.iter().any(|(_, b)| b.is_some());
    if down && !buttons && press.is_some_and(|p| origin != Some(p.origin)) {
        press = None;
    }
    let mut out = None;
    // The keys of this frame's button events.
    let mut keys_seen = egui::Modifiers::NONE;
    for (p, button) in events {
        match button {
            None => {
                if let Some(pr) = &mut press {
                    pr.moved |= pr.origin.distance(p) > threshold;
                }
            }
            Some((true, keys)) => {
                keys_seen |= keys;
                // A new press: on this widget, or elsewhere.
                press = (r.is_pointer_button_down_on() || r.clicked()).then(|| {
                    let mut pr = Press {
                        origin: p,
                        moved: false,
                        keys: Keys::default(),
                    };
                    pr.keys.add(keys);
                    pr
                });
            }
            Some((false, keys)) => {
                keys_seen |= keys;
                if let Some(mut pr) = press.take() {
                    pr.moved |= pr.origin.distance(p) > threshold;
                    pr.keys.add(keys);
                    if !pr.moved {
                        out = Some(pr.keys);
                    }
                }
            }
        }
    }
    match &mut press {
        Some(pr) if down => pr.keys.add(held),
        // The release never came (the window lost the pointer).
        _ => press = None,
    }
    // (Most rows are never pressed: nothing to keep, nothing to forget.)
    if press.is_some() || stored.is_some() {
        ctx.data_mut(|d| match press {
            Some(pr) => {
                d.insert_temp(id, pr);
            }
            None => d.remove::<Press>(id),
        });
    }
    if out.is_none() && press.is_none() && r.clicked() {
        // A click egui gave the widget that was not followed here.
        let mut keys = Keys::default();
        keys.add(keys_seen | held);
        out = Some(keys);
    }
    out
}
