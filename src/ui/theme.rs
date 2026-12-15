use egui::{
    Align, Color32, Context, CornerRadius, FontId, Frame, Margin, RichText, Stroke, TextEdit,
    TextStyle, Ui, Vec2,
};

#[derive(Debug, Clone, Copy)]
pub struct ThemeColors {
    pub canvas: Color32,
    pub chrome: Color32,
    pub card: Color32,
    pub input: Color32,
    pub border: Color32,
    pub border_control: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub text_disabled: Color32,
    pub accent: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,
    pub donate_fg: Color32,
    pub donate_bg: Color32,
    pub stripe: Color32,
}

impl ThemeColors {
    pub fn for_mode(dark: bool) -> Self {
        if dark {
            Self {
                canvas: Color32::from_rgb(25, 27, 31),
                chrome: Color32::from_rgb(32, 34, 39),
                card: Color32::from_rgb(37, 40, 46),
                input: Color32::from_rgb(21, 23, 26),
                border: Color32::from_rgb(50, 54, 63),
                border_control: Color32::from_rgb(72, 78, 92),
                text_primary: Color32::from_rgb(236, 238, 242),
                text_secondary: Color32::from_rgb(155, 161, 174),
                text_muted: Color32::from_rgb(115, 122, 136),
                text_disabled: Color32::from_rgb(134, 141, 155),
                accent: Color32::from_rgb(10, 132, 255),
                success: Color32::from_rgb(48, 209, 88),
                warning: Color32::from_rgb(255, 159, 10),
                danger: Color32::from_rgb(255, 69, 58),
                donate_fg: Color32::from_rgb(245, 197, 66),
                donate_bg: Color32::from_rgba_unmultiplied(245, 197, 66, 28),
                stripe: Color32::from_rgba_unmultiplied(255, 255, 255, 5),
            }
        } else {
            Self {
                canvas: Color32::from_rgb(245, 245, 247),
                chrome: Color32::from_rgb(236, 236, 241),
                card: Color32::from_rgb(255, 255, 255),
                input: Color32::from_rgb(255, 255, 255),
                border: Color32::from_rgb(212, 217, 224),
                border_control: Color32::from_rgb(184, 191, 201),
                text_primary: Color32::from_rgb(29, 29, 31),
                text_secondary: Color32::from_rgb(110, 110, 115),
                text_muted: Color32::from_rgb(142, 142, 147),
                text_disabled: Color32::from_rgb(142, 142, 147),
                accent: Color32::from_rgb(0, 122, 255),
                success: Color32::from_rgb(36, 138, 61),
                warning: Color32::from_rgb(201, 52, 0),
                danger: Color32::from_rgb(215, 0, 21),
                donate_fg: Color32::from_rgb(138, 90, 0),
                donate_bg: Color32::from_rgba_unmultiplied(245, 180, 0, 32),
                stripe: Color32::from_rgba_unmultiplied(0, 0, 0, 6),
            }
        }
    }
}

pub fn apply_macos_theme(ctx: &Context, dark: bool) -> ThemeColors {
    let t = ThemeColors::for_mode(dark);
    let mut style = (*ctx.style()).clone();

    let mut visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };

    visuals.dark_mode = dark;
    visuals.window_fill = t.card;
    visuals.panel_fill = t.canvas;
    visuals.extreme_bg_color = t.input;
    visuals.faint_bg_color = t.stripe;
    visuals.code_bg_color = t.input;
    visuals.override_text_color = Some(t.text_primary);

    let ctrl_radius = CornerRadius::same(6);
    let win_radius = CornerRadius::same(10);
    visuals.window_corner_radius = win_radius;
    visuals.menu_corner_radius = ctrl_radius;
    visuals.window_stroke = Stroke::new(1.0_f32, t.border);

    visuals.selection.bg_fill = t.accent;
    visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);

    visuals.widgets.noninteractive.bg_fill = t.card;
    visuals.widgets.noninteractive.weak_bg_fill = t.chrome;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, t.text_primary);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, t.border);
    visuals.widgets.noninteractive.corner_radius = ctrl_radius;

    visuals.widgets.inactive.bg_fill = t.input;
    visuals.widgets.inactive.weak_bg_fill = t.card;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, t.text_primary);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, t.border_control);
    visuals.widgets.inactive.corner_radius = ctrl_radius;

    visuals.widgets.hovered.bg_fill = if dark {
        Color32::from_rgb(47, 51, 59)
    } else {
        Color32::from_rgb(240, 242, 246)
    };
    visuals.widgets.hovered.weak_bg_fill = visuals.widgets.hovered.bg_fill;
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, t.text_primary);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, t.accent.gamma_multiply(0.7));
    visuals.widgets.hovered.corner_radius = ctrl_radius;

    visuals.widgets.active.bg_fill = t.accent.gamma_multiply(0.22);
    visuals.widgets.active.weak_bg_fill = t.accent.gamma_multiply(0.22);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, t.text_primary);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, t.accent);
    visuals.widgets.active.corner_radius = ctrl_radius;

    style.visuals = visuals;
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.window_margin = Margin::same(16);
    style.spacing.button_padding = Vec2::new(12.0, 5.0);
    style.spacing.interact_size = Vec2::new(36.0, 28.0);

    style
        .text_styles
        .insert(TextStyle::Heading, FontId::proportional(16.0));
    style
        .text_styles
        .insert(TextStyle::Body, FontId::proportional(13.0));
    style
        .text_styles
        .insert(TextStyle::Button, FontId::proportional(13.0));
    style
        .text_styles
        .insert(TextStyle::Small, FontId::proportional(11.5));

    ctx.set_style(style);
    t
}

pub fn card_frame(t: &ThemeColors) -> Frame {
    Frame::new()
        .fill(t.card)
        .stroke(Stroke::new(1.0_f32, t.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(14))
}

pub fn chrome_panel_frame(t: &ThemeColors) -> Frame {
    Frame::new()
        .fill(t.chrome)
        .inner_margin(Margin::symmetric(16, 10))
}

pub fn styled_text_edit<'a>(text: &'a mut String, width: f32, hint: &'a str) -> TextEdit<'a> {
    TextEdit::singleline(text)
        .desired_width(width)
        .min_size(Vec2::new(width, 28.0))
        .margin(Margin::symmetric(10, 6))
        .vertical_align(Align::Center)
        .hint_text(hint)
}

pub fn primary_button(ui: &mut Ui, t: &ThemeColors, label: &str, enabled: bool) -> egui::Response {
    let disabled_bg = if t.canvas.r() < 128 {
        Color32::from_rgb(35, 38, 45)
    } else {
        Color32::from_rgb(229, 232, 238)
    };
    let disabled_border = if t.canvas.r() < 128 {
        Color32::from_rgb(54, 59, 70)
    } else {
        t.border
    };
    let text = RichText::new(label)
        .color(if enabled {
            Color32::WHITE
        } else {
            t.text_disabled
        })
        .strong();
    let btn = egui::Button::new(text)
        .min_size(Vec2::new(0.0, 28.0))
        .fill(if enabled { t.accent } else { disabled_bg })
        .stroke(Stroke::new(
            1.0_f32,
            if enabled { t.accent } else { disabled_border },
        ))
        .corner_radius(CornerRadius::same(6));
    ui.add_enabled(enabled, btn)
}

pub fn secondary_button(ui: &mut Ui, t: &ThemeColors, label: &str, enabled: bool) -> egui::Response {
    let disabled_bg = if t.canvas.r() < 128 {
        Color32::from_rgb(35, 38, 45)
    } else {
        Color32::from_rgb(236, 238, 242)
    };
    let disabled_border = if t.canvas.r() < 128 {
        Color32::from_rgb(54, 59, 70)
    } else {
        t.border
    };
    let text = RichText::new(label).color(if enabled {
        t.text_primary
    } else {
        t.text_disabled
    });
    let btn = egui::Button::new(text)
        .min_size(Vec2::new(0.0, 28.0))
        .fill(if enabled { t.card } else { disabled_bg })
        .stroke(Stroke::new(
            1.0_f32,
            if enabled {
                t.border_control
            } else {
                disabled_border
            },
        ))
        .corner_radius(CornerRadius::same(6));
    ui.add_enabled(enabled, btn)
}

pub fn danger_button(ui: &mut Ui, t: &ThemeColors, label: &str, enabled: bool) -> egui::Response {
    let disabled_bg = if t.canvas.r() < 128 {
        Color32::from_rgb(35, 38, 45)
    } else {
        Color32::from_rgb(236, 238, 242)
    };
    let disabled_border = if t.canvas.r() < 128 {
        Color32::from_rgb(54, 59, 70)
    } else {
        t.border
    };
    let text = RichText::new(label).color(if enabled {
        t.danger
    } else {
        t.text_disabled
    });
    let btn = egui::Button::new(text)
        .min_size(Vec2::new(0.0, 28.0))
        .fill(if enabled {
            t.danger.gamma_multiply(0.14)
        } else {
            disabled_bg
        })
        .stroke(Stroke::new(
            1.0_f32,
            if enabled {
                t.danger.gamma_multiply(0.45)
            } else {
                disabled_border
            },
        ))
        .corner_radius(CornerRadius::same(6));
    ui.add_enabled(enabled, btn)
}

pub fn donate_button(ui: &mut Ui, t: &ThemeColors, label: &str) -> egui::Response {
    let text = RichText::new(label).color(t.donate_fg).strong();
    let btn = egui::Button::new(text)
        .min_size(Vec2::new(0.0, 28.0))
        .fill(t.donate_bg)
        .stroke(Stroke::new(1.0_f32, t.donate_fg.gamma_multiply(0.42)))
        .corner_radius(CornerRadius::same(6));
    ui.add(btn)
}

pub fn status_pill(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) -> egui::Response {
    let font = FontId::proportional(11.5);
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, fg);
    let size = Vec2::new((galley.size().x + 16.0).max(38.0), 22.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        let radius = CornerRadius::same(11);
        ui.painter().rect_filled(rect, radius, bg);
        ui.painter().rect_stroke(
            rect,
            radius,
            Stroke::new(1.0_f32, fg.gamma_multiply(0.32)),
            egui::StrokeKind::Inside,
        );
        ui.painter().galley(
            egui::pos2(
                rect.center().x - galley.size().x * 0.5,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            fg,
        );
    }
    response
}

pub fn status_dot(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(10.0, 10.0), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().circle_filled(rect.center(), 4.0, color);
    }
}

pub fn segmented_tab_button(
    ui: &mut Ui,
    t: &ThemeColors,
    selected: bool,
    label: &str,
    width: f32,
) -> egui::Response {
    let text = RichText::new(label).color(if selected {
        t.text_primary
    } else {
        t.text_secondary
    });
    let btn = egui::Button::new(text)
        .min_size(Vec2::new(width, 24.0))
        .fill(if selected { t.card } else { Color32::TRANSPARENT })
        .stroke(if selected {
            Stroke::new(1.0_f32, t.border)
        } else {
            Stroke::NONE
        })
        .corner_radius(CornerRadius::same(6));
    ui.add(btn)
}

pub fn centered_overlay_backdrop(ctx: &Context) {
    let screen_rect = ctx.screen_rect();
    let layer = egui::LayerId::new(
        egui::Order::Background,
        egui::Id::new("modal_backdrop_dim"),
    );
    let painter = ctx.layer_painter(layer);
    painter.rect_filled(
        screen_rect,
        CornerRadius::ZERO,
        Color32::from_rgba_unmultiplied(0, 0, 0, 120),
    );
}
