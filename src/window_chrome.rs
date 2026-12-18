use eframe::egui::{
    self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2, ViewportCommand,
};

/// Windows uses its native title bar: eframe/winit with `decorations = false` shifts clicks
/// below the cursor (egui#7108) and loses native edge resizing and Aero Snap.
pub const CUSTOM: bool = !cfg!(target_os = "windows");
pub const HEIGHT: f32 = 32.0;

pub fn bar_height() -> f32 {
    if CUSTOM { HEIGHT } else { 0.0 }
}
const BACKGROUND: Color32 = Color32::from_rgb(12, 12, 16);
const BORDER: Color32 = Color32::from_rgb(36, 36, 44);
const MUTED: Color32 = Color32::from_rgb(140, 142, 154);
const TEXT: Color32 = Color32::from_rgb(241, 242, 246);
const AMBER: Color32 = Color32::from_rgb(245, 158, 11);

pub fn show(ctx: &egui::Context, track_name: &str) {
    let (fullscreen, maximized, focused) = ctx.input(|i| {
        (
            i.viewport().fullscreen.unwrap_or(false),
            i.viewport().maximized.unwrap_or(false),
            i.viewport().focused.unwrap_or(true),
        )
    });
    let command = ctx.input_mut(|i| {
        if i.consume_key(egui::Modifiers::COMMAND, egui::Key::Q)
            || i.consume_key(egui::Modifiers::COMMAND, egui::Key::W)
        {
            return Some(ViewportCommand::Close);
        }
        if i.consume_key(egui::Modifiers::COMMAND, egui::Key::M) {
            return Some(ViewportCommand::Minimized(true));
        }
        if i.consume_key(
            egui::Modifiers {
                ctrl: true,
                ..egui::Modifiers::COMMAND
            },
            egui::Key::F,
        ) {
            return Some(ViewportCommand::Fullscreen(!fullscreen));
        }
        None
    });
    if let Some(command) = command {
        ctx.send_viewport_cmd(command);
    }
    if !CUSTOM {
        let title = format!("DATABEND — {track_name}");
        let id = egui::Id::new("native-window-title");
        let (first, changed) = ctx.data_mut(|d| {
            let prev = d.get_temp_mut_or_default::<String>(id);
            let first = prev.is_empty();
            if *prev != title {
                *prev = title.clone();
                (first, true)
            } else {
                (first, false)
            }
        });
        if first {
            ctx.send_viewport_cmd(ViewportCommand::SetTheme(egui::SystemTheme::Dark));
        }
        if changed {
            ctx.send_viewport_cmd(ViewportCommand::Title(title));
        }
        return;
    }
    egui::TopBottomPanel::top("custom-window-bar")
        .exact_height(HEIGHT)
        .frame(egui::Frame::new().fill(BACKGROUND))
        .show(ctx, |ui| {
            let rect = ui.max_rect();
            let controls_left = rect.right() - 4.0 * 38.0;
            let drag_rect = Rect::from_min_max(rect.min, Pos2::new(controls_left, rect.bottom()));
            let drag = ui.interact(
                drag_rect,
                ui.id().with("drag-window"),
                Sense::click_and_drag(),
            );
            if drag.double_clicked() && !fullscreen {
                ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
            } else if drag.drag_started() && !fullscreen {
                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
            }
            let painter = ui
                .painter()
                .with_clip_rect(drag_rect.shrink2(Vec2::new(14.0, 0.0)));
            let y = rect.center().y;
            painter.circle_filled(
                Pos2::new(rect.left() + 17.0, y),
                2.5,
                if focused { AMBER } else { MUTED },
            );
            painter.text(
                Pos2::new(rect.left() + 29.0, y),
                Align2::LEFT_CENTER,
                "DATABEND",
                FontId::monospace(10.0),
                if focused { TEXT } else { MUTED },
            );
            painter.line_segment(
                [
                    Pos2::new(rect.left() + 103.0, y - 5.0),
                    Pos2::new(rect.left() + 103.0, y + 5.0),
                ],
                Stroke::new(1.0, BORDER),
            );
            painter.text(
                Pos2::new(rect.left() + 117.0, y),
                Align2::LEFT_CENTER,
                track_name,
                FontId::proportional(11.0),
                MUTED,
            );
            ui.painter().line_segment(
                [rect.left_bottom(), rect.right_bottom()],
                Stroke::new(1.0, BORDER),
            );

            for (index, label) in [
                "Minimize",
                if maximized || fullscreen {
                    "Restore Window"
                } else {
                    "Maximize"
                },
                if fullscreen {
                    "Exit Fullscreen"
                } else {
                    "Enter Fullscreen"
                },
                "Close Window",
            ]
            .iter()
            .enumerate()
            {
                let r = Rect::from_min_size(
                    Pos2::new(controls_left + index as f32 * 38.0, rect.top()),
                    Vec2::new(38.0, HEIGHT),
                );
                let response = ui.interact(r, ui.id().with(index), Sense::click());
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, *label)
                });
                let color = if response.hovered() { TEXT } else { MUTED };
                if response.hovered() || response.has_focus() {
                    ui.painter().rect_filled(
                        r.shrink(3.0),
                        3,
                        if index == 3 {
                            Color32::from_rgb(155, 44, 48)
                        } else {
                            Color32::from_rgb(36, 36, 44)
                        },
                    );
                }
                let c = r.center();
                let p = ui.painter();
                let stroke = Stroke::new(1.2, color);
                match index {
                    0 => {
                        p.line_segment([c + Vec2::new(-5.0, 2.0), c + Vec2::new(5.0, 2.0)], stroke);
                    }
                    1 => {
                        let square = Rect::from_center_size(c, Vec2::splat(10.0));
                        if maximized {
                            p.rect_stroke(
                                square.translate(Vec2::new(2.0, -2.0)),
                                0,
                                stroke,
                                egui::StrokeKind::Inside,
                            );
                        }
                        p.rect(square, 0, BACKGROUND, stroke, egui::StrokeKind::Inside);
                    }
                    2 => {
                        for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                            let corner = c + Vec2::new(x * 5.0, y * 5.0);
                            let step = if fullscreen { -1.0 } else { 1.0 };
                            let a = if fullscreen {
                                c + Vec2::new(x * 2.0, y * 2.0)
                            } else {
                                corner
                            };
                            p.line_segment([a + Vec2::new(-x * 3.0 * step, 0.0), a], stroke);
                            p.line_segment([a, a + Vec2::new(0.0, -y * 3.0 * step)], stroke);
                        }
                    }
                    _ => {
                        p.line_segment(
                            [c + Vec2::new(-4.0, -4.0), c + Vec2::new(4.0, 4.0)],
                            stroke,
                        );
                        p.line_segment(
                            [c + Vec2::new(-4.0, 4.0), c + Vec2::new(4.0, -4.0)],
                            stroke,
                        );
                    }
                }
                if response.clicked() {
                    ctx.send_viewport_cmd(match index {
                        0 => ViewportCommand::Minimized(true),
                        1 if fullscreen => ViewportCommand::Fullscreen(false),
                        1 => ViewportCommand::Maximized(!maximized),
                        2 => ViewportCommand::Fullscreen(!fullscreen),
                        _ => ViewportCommand::Close,
                    });
                }
                response.on_hover_text(*label);
            }
        });
}
