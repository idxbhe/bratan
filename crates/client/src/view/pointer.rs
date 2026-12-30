//! Mouse input in the terminal area. Positions enter in client pixels.
use super::{ClientMsg, Instant, MouseButton, PaneCmd, PaneId, WindowView};
use crate::selection::SelAction;
use bratan_proto::{Mods, MouseAction, MouseEvent};

#[derive(Clone, Copy)]
pub(super) struct PaneDrag {
    pane: PaneId,
    /// Last report for an application drag. Local selections have no report.
    report: Option<MouseEvent>,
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
        event.y_px = (event.y_px - (pv.rect.y + look.pad.1) as f32)
            .clamp(0., (u32::from(pv.cells.1) * ch).saturating_sub(1) as f32);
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
        } else if event.action == MouseAction::Release {
            return None; // A cancelled gesture or a click handled by the UI.
        } else if pv.mouse_tracking && !event.mods.has(Mods::SHIFT) {
            if event.action == MouseAction::Press {
                self.pane_drag = Some(PaneDrag {
                    pane,
                    report: Some(event),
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
                self.pane_drag = Some(PaneDrag { pane, report: None });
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
