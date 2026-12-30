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
    pub fn dark() -> Self {
        Self {
            canvas: Color32::from_rgb(20, 22, 26),       // #14161A
            chrome: Color32::from_rgb(27, 30, 36),       // #1B1E24
            card: Color32::from_rgb(33, 37, 44),         // #21252C
            input: Color32::from_rgb(16, 18, 22),        // #101216
            border: Color32::from_rgb(44, 49, 59),       // #2C313B
            border_control: Color32::from_rgb(62, 69, 84), // #3E4554
            text_primary: Color32::from_rgb(238, 240, 244), // #EEF0F4
            text_secondary: Color32::from_rgb(152, 160, 176), // #98A0B0
            text_muted: Color32::from_rgb(108, 116, 132),   // #6C7484
            text_disabled: Color32::from_rgb(112, 119, 134),
            accent: Color32::from_rgb(10, 132, 255),
            success: Color32::from_rgb(48, 209, 88),
            warning: Color32::from_rgb(255, 159, 10),
            danger: Color32::from_rgb(255, 69, 58),
            donate_fg: Color32::from_rgb(235, 188, 72),
            donate_bg: Color32::from_rgba_unmultiplied(235, 188, 72, 22),
            stripe: Color32::from_rgba_unmultiplied(255, 255, 255, 4),
        }
    }
}

pub fn apply_macos_theme(ctx: &Context) -> ThemeColors {
    let t = ThemeColors::dark();
    let mut style = (*ctx.style()).clone();

    let mut visuals = egui::Visuals::dark();

    visuals.dark_mode = true;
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

    visuals.widgets.hovered.bg_fill = Color32::from_rgb(43, 48, 57);
    visuals.widgets.hovered.weak_bg_fill = visuals.widgets.hovered.bg_fill;
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, t.text_primary);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, t.accent.gamma_multiply(0.65));
    visuals.widgets.hovered.corner_radius = ctrl_radius;

    visuals.widgets.active.bg_fill = t.accent.gamma_multiply(0.2);
    visuals.widgets.active.weak_bg_fill = t.accent.gamma_multiply(0.2);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, t.text_primary);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, t.accent);
    visuals.widgets.active.corner_radius = ctrl_radius;

    style.visuals = visuals;
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.window_margin = Margin::same(16);
    style.spacing.button_padding = Vec2::new(10.0, 4.0);
    style.spacing.interact_size = Vec2::new(32.0, 28.0);

    style
        .text_styles
        .insert(TextStyle::Heading, FontId::proportional(16.0));
    style
        .text_styles
        .insert(TextStyle::Body, FontId::proportional(13.0));
    style
        .text_styles
        .insert(TextStyle::Button, FontId::proportional(12.5));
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

pub fn table_container_frame(t: &ThemeColors) -> Frame {
    Frame::new()
        .fill(t.card)
        .stroke(Stroke::new(1.0_f32, t.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(0, 2))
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

fn disabled_colors() -> (Color32, Color32) {
    (Color32::from_rgb(30, 33, 40), Color32::from_rgb(44, 49, 59))
}

pub fn primary_button(ui: &mut Ui, t: &ThemeColors, label: &str, enabled: bool) -> egui::Response {
    let (disabled_bg, disabled_border) = disabled_colors();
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

pub fn tinted_accent_button(
    ui: &mut Ui,
    t: &ThemeColors,
    label: &str,
    enabled: bool,
) -> egui::Response {
    let (disabled_bg, disabled_border) = disabled_colors();
    let text = RichText::new(label)
        .color(if enabled { t.accent } else { t.text_disabled })
        .strong();
    let fill = if enabled {
        t.accent.gamma_multiply(0.16)
    } else {
        disabled_bg
    };
    let stroke = if enabled {
        t.accent.gamma_multiply(0.42)
    } else {
        disabled_border
    };
    let btn = egui::Button::new(text)
        .min_size(Vec2::new(0.0, 26.0))
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, stroke))
        .corner_radius(CornerRadius::same(6));
    ui.add_enabled(enabled, btn)
}

pub fn secondary_button(ui: &mut Ui, t: &ThemeColors, label: &str, enabled: bool) -> egui::Response {
    let (disabled_bg, disabled_border) = disabled_colors();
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

pub fn ghost_button(ui: &mut Ui, t: &ThemeColors, label: &str, enabled: bool) -> egui::Response {
    let text = RichText::new(label).color(if enabled {
        t.text_secondary
    } else {
        t.text_disabled
    });
    let btn = egui::Button::new(text)
        .min_size(Vec2::new(0.0, 26.0))
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(6));
    ui.add_enabled(enabled, btn)
}

pub fn ghost_danger_button(
    ui: &mut Ui,
    t: &ThemeColors,
    label: &str,
    enabled: bool,
) -> egui::Response {
    ui.scope(|ui| {
        if enabled {
            let v = &mut ui.visuals_mut().widgets;
            v.hovered.bg_fill = t.danger.gamma_multiply(0.14);
            v.hovered.weak_bg_fill = v.hovered.bg_fill;
            v.hovered.bg_stroke = Stroke::new(1.0_f32, t.danger.gamma_multiply(0.35));
            v.hovered.fg_stroke = Stroke::new(1.0_f32, t.danger);
            v.active.bg_fill = t.danger.gamma_multiply(0.22);
            v.active.weak_bg_fill = v.active.bg_fill;
            v.active.bg_stroke = Stroke::new(1.0_f32, t.danger.gamma_multiply(0.5));
        }
        let text = RichText::new(label).color(if enabled {
            t.text_muted
        } else {
            t.text_disabled
        });
        let btn = egui::Button::new(text)
            .min_size(Vec2::new(0.0, 26.0))
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(6));
        ui.add_enabled(enabled, btn)
    })
    .inner
}

pub fn danger_button(ui: &mut Ui, t: &ThemeColors, label: &str, enabled: bool) -> egui::Response {
    let (disabled_bg, disabled_border) = disabled_colors();
    let text = RichText::new(label).color(if enabled {
        t.danger
    } else {
        t.text_disabled
    });
    let btn = egui::Button::new(text)
        .min_size(Vec2::new(0.0, 26.0))
        .fill(if enabled {
            t.danger.gamma_multiply(0.13)
        } else {
            disabled_bg
        })
        .stroke(Stroke::new(
            1.0_f32,
            if enabled {
                t.danger.gamma_multiply(0.4)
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
        .stroke(Stroke::new(1.0_f32, t.donate_fg.gamma_multiply(0.38)))
        .corner_radius(CornerRadius::same(6));
    ui.add(btn)
}

pub fn status_pill(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) -> egui::Response {
    let font = FontId::proportional(11.0);
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, fg);
    let size = Vec2::new((galley.size().x + 14.0).max(34.0), 20.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        let radius = CornerRadius::same(10);
        ui.painter().rect_filled(rect, radius, bg);
        ui.painter().rect_stroke(
            rect,
            radius,
            Stroke::new(1.0_f32, fg.gamma_multiply(0.28)),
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

pub fn inline_tag(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) -> egui::Response {
    let font = FontId::proportional(11.0);
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, fg);
    let size = Vec2::new((galley.size().x + 14.0).max(34.0), 20.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().rect_filled(rect, CornerRadius::same(5), bg);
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

pub fn inline_status_dot_label(ui: &mut Ui, dot_color: Color32, text: &str, text_color: Color32) {
    let font = FontId::proportional(11.5);
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, text_color);
    let dot_d = 7.0;
    let gap = 6.0;
    let size = Vec2::new(dot_d + gap + galley.size().x, galley.size().y.max(16.0));
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        let dot_center = egui::pos2(rect.left() + dot_d * 0.5, rect.center().y);
        ui.painter().circle_filled(dot_center, dot_d * 0.5, dot_color);
        ui.painter().galley(
            egui::pos2(
                rect.left() + dot_d + gap,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            text_color,
        );
    }
}

pub fn status_dot(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(8.0, 8.0), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().circle_filled(rect.center(), 3.5, color);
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

pub fn format_count(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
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
        Color32::from_rgba_unmultiplied(0, 0, 0, 125),
    );
}
