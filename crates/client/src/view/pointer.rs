//! Mouse input in the terminal area. Positions enter in client pixels.
use super::{ClientMsg, Duration, Instant, MouseButton, PaneCmd, PaneId, WindowView};
use crate::selection::SelAction;
use bratan_proto::pane::ScrollTo;
use bratan_proto::{Mods, MouseAction, MouseEvent, Scrollbar};

const SCROLL_INTERVAL: Duration = Duration::from_millis(50);

#[derive(Clone, Copy)]
pub(super) struct PaneDrag {
    pane: PaneId,
    /// Last report for an application drag. Local selections have no report.
    report: Option<MouseEvent>,
    /// Next step and signed rows while a local drag is beyond the grid.
    auto_scroll: Option<(Instant, i32)>,
}

impl PaneDrag {
    fn button(self) -> MouseButton {
        self.report
            .and_then(|m| m.button)
            .unwrap_or(MouseButton::Left)
    }
}

impl WindowView {
    pub fn drag_pane(&self) -> Option<PaneId> {
        self.pane_drag.map(|d| d.pane)
    }

    pub fn selecting(&self) -> bool {
        self.drag_pane()
            .and_then(|pane| self.panes.get(&pane))
            .is_some_and(|pv| pv.sel.selecting())
    }

    /// Keep both commands on the captured pane. Resolve the endpoint after the
    /// terminal has applied the scroll, including any clamping at either end.
    pub fn scroll_selection(&mut self, scroll: ScrollTo) -> Option<[ClientMsg; 2]> {
        let pane = self.drag_pane()?;
        let range = self.panes.get_mut(&pane)?.sel.scroll()?;
        Some(
            [PaneCmd::Scroll(scroll), PaneCmd::SetSelection(Some(range))]
                .map(|cmd| ClientMsg::Cmd { pane, cmd }),
        )
    }

    pub(super) fn selection_deadline(&self) -> Option<Instant> {
        self.pane_drag?.auto_scroll.map(|(due, _)| due)
    }

    /// Stop requesting full selection frames once there is no more history in this direction.
    pub fn selection_viewport(&mut self, pane: PaneId, bar: Scrollbar) {
        if let Some(drag) = &mut self.pane_drag
            && drag.pane == pane
            && let Some((_, delta)) = drag.auto_scroll
            && ((delta < 0 && bar.offset == 0)
                || (delta > 0 && bar.offset >= bar.total.saturating_sub(bar.len)))
        {
            drag.auto_scroll = None;
        }
    }

    pub fn auto_scroll_selection(&mut self, now: Instant) -> Option<[ClientMsg; 2]> {
        let (due, delta) = self.pane_drag.as_mut()?.auto_scroll.as_mut()?;
        if now < *due {
            return None;
        }
        *due = now + SCROLL_INTERVAL;
        let delta = *delta;
        self.scroll_selection(ScrollTo::Delta(delta))
    }

    pub fn drag_button(&self) -> Option<MouseButton> {
        if self.dragging() || self.dragging_tab() {
            return Some(MouseButton::Left);
        }
        self.pane_drag.map(PaneDrag::button)
    }

    /// End capture without copying a selection or committing a tab drop.
    pub fn cancel_drag(&mut self) -> Vec<ClientMsg> {
        self.release();
        self.drag = None;
        if let Some(drag) = self.pane_drag.take()
            && let Some(pv) = self.panes.get_mut(&drag.pane)
        {
            if let Some(mut event) = drag.report {
                event.action = MouseAction::Release;
                return vec![ClientMsg::Cmd {
                    pane: drag.pane,
                    cmd: PaneCmd::Mouse(event),
                }];
            }
            pv.sel.cancel();
        }
        if self.dragging_tab() {
            self.cancel_tab_drag()
        } else {
            Vec::new()
        }
    }

    /// Keep the original gesture even when the pointer crosses a split or Shift changes.
    pub fn pane_mouse(
        &mut self,
        pane: PaneId,
        mut event: MouseEvent,
        now: Instant,
        copy_on_select: bool,
    ) -> Option<ClientMsg> {
        let wheel = matches!(
            event.button,
            Some(MouseButton::WheelUp | MouseButton::WheelDown)
        );
        let pane = if wheel {
            pane
        } else {
            self.drag_pane().unwrap_or(pane)
        };
        let look = self.look(pane);
        let pv = self.panes.get_mut(&pane)?;
        let (cw, ch) = look.cell;
        event.x_px = (event.x_px - (pv.rect.x + look.pad.0) as f32)
            .clamp(0., (u32::from(pv.cells.0) * cw).saturating_sub(1) as f32);
        let y = event.y_px - (pv.rect.y + look.pad.1) as f32;
        let height = u32::from(pv.cells.1) * ch;
        event.y_px = y.clamp(0., height.saturating_sub(1) as f32);
        let report = |m| {
            Some(ClientMsg::Cmd {
                pane,
                cmd: PaneCmd::Mouse(m),
            })
        };
        if wheel {
            return report(event);
        }
        if let Some(drag) = &mut self.pane_drag {
            let button = drag.button();
            match event.action {
                MouseAction::Press => return None,
                MouseAction::Release if event.button != Some(button) => return None,
                _ => {}
            }
            if drag.report.is_some() {
                event.button = Some(button);
                drag.report = Some(event);
                if event.action == MouseAction::Release {
                    self.pane_drag = None;
                }
                return report(event);
            }
            if event.action == MouseAction::Motion && pv.sel.selecting() {
                let outside = y - event.y_px;
                drag.auto_scroll = if outside == 0. {
                    None
                } else {
                    let rows = (outside / ch as f32).abs().ceil().min(6.) as i32;
                    let due = drag.auto_scroll.map_or(now + SCROLL_INTERVAL, |(t, _)| t);
                    Some((due, if outside < 0. { -rows } else { rows }))
                };
            }
        } else if event.action == MouseAction::Release {
            return None; // A cancelled gesture or a click handled by the UI.
        } else if pv.mouse_tracking && !event.mods.has(Mods::SHIFT) {
            if event.action == MouseAction::Press {
                self.pane_drag = Some(PaneDrag {
                    pane,
                    report: Some(event),
                    auto_scroll: None,
                });
            }
            return report(event);
        }
        let cell = (
            (event.x_px / cw as f32) as u16,
            (event.y_px / ch as f32) as u16,
        );
        let cmd = match (event.action, event.button) {
            (MouseAction::Press, Some(MouseButton::Left)) => {
                self.pane_drag = Some(PaneDrag {
                    pane,
                    report: None,
                    auto_scroll: None,
                });
                match pv.sel.press(cell, now, event.mods.has(Mods::ALT)) {
                    SelAction::Start => PaneCmd::SetSelection(None),
                    SelAction::Word { x, y } => PaneCmd::SelectWord { x, y },
                    SelAction::Line { y } => PaneCmd::SelectLine { y },
                }
            }
            (MouseAction::Motion, _) if self.pane_drag.is_some() => {
                PaneCmd::SetSelection(Some(pv.sel.drag(cell)?))
            }
            (MouseAction::Release, Some(MouseButton::Left)) => {
                self.pane_drag = None;
                (pv.sel.finish() && copy_on_select).then_some(PaneCmd::CopySelection)?
            }
            _ => return None,
        };
        Some(ClientMsg::Cmd { pane, cmd })
    }
}
