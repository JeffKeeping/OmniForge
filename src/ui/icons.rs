use crate::ui::theme::{ease_winui, there_and_back};
use egui::{pos2, vec2, Color32, Painter, Pos2, Rect, Stroke, Vec2};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconKind {
    Dashboard,
    Trash,
    Package,
    Activity,
    Memory,
    Download,
    Search,
    Shield,
    ShieldCheck,
    Sun,
    Moon,
    Minus,
    Maximize,
    Close,
    Refresh,
    Folder,
    File,
    Key,
    Sparkles,
    Play,
    Pause,
    Plus,
    ChevronRight,
    ChevronDown,
    Copy,
    Clipboard,
    Globe,
    Check,
    Alert,
    Clock,
    Thermometer,
    HardDrive,
    CheckCircle,
    Power,
    ExternalLink,
    Info,
    Scan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconMotion {
    None,
    Pop,
    Swing,
    Spin,
    NudgeDown,
    NudgeRight,
}

/// Computes Argus-inspired one-shot hover micro-motion transform (settles cleanly on whole pixels).
pub fn icon_motion_transform(
    ctx: &egui::Context,
    id: egui::Id,
    hovered: bool,
    motion: IconMotion,
) -> (f32, f32, Vec2) {
    if motion == IconMotion::None {
        return (1.0, 0.0, Vec2::ZERO);
    }
    let dur = match motion {
        IconMotion::Spin => 0.34,
        IconMotion::Swing => 0.30,
        _ => 0.24,
    };
    let t = ctx.animate_value_with_time(id.with("imot"), if hovered { 1.0 } else { 0.0 }, dur);
    if t <= 0.001 || (t >= 0.999 && motion != IconMotion::NudgeRight) {
        return (1.0, 0.0, Vec2::ZERO);
    }
    match motion {
        IconMotion::Pop => (1.0 + 0.13 * there_and_back(t), 0.0, Vec2::ZERO),
        IconMotion::Swing => (1.0, 0.20 * (std::f32::consts::PI * 2.0 * t).sin() * (1.0 - t), Vec2::ZERO),
        IconMotion::Spin => (1.0, std::f32::consts::PI * ease_winui(t), Vec2::ZERO),
        IconMotion::NudgeDown => (1.0, 0.0, vec2(0.0, 2.2 * there_and_back(t))),
        IconMotion::NudgeRight => (1.0, 0.0, vec2(3.0 * ease_winui(t), 0.0)),
        IconMotion::None => (1.0, 0.0, Vec2::ZERO),
    }
}

fn xform(c: Pos2, dx: f32, dy: f32, scale: f32, angle: f32, shift: Vec2) -> Pos2 {
    let sx = dx * scale;
    let sy = dy * scale;
    let (s, cs) = angle.sin_cos();
    pos2(c.x + sx * cs - sy * s + shift.x, c.y + sx * s + sy * cs + shift.y)
}

/// Paints crisp anti-aliased Fluent 2 vector icons directly via `egui::Painter`.
pub fn paint_icon(
    painter: &Painter,
    center: Pos2,
    size: f32,
    kind: IconKind,
    color: Color32,
    stroke_w: f32,
) {
    paint_icon_transformed(painter, center, size, kind, color, stroke_w, 1.0, 0.0, Vec2::ZERO);
}

#[allow(clippy::too_many_arguments)]
pub fn paint_icon_transformed(
    painter: &Painter,
    center: Pos2,
    size: f32,
    kind: IconKind,
    color: Color32,
    stroke_w: f32,
    scale: f32,
    angle: f32,
    shift: Vec2,
) {
    let r = size * 0.5;
    let s = Stroke::new(stroke_w, color);
    let p = |nx: f32, ny: f32| xform(center, nx * r, ny * r, scale, angle, shift);
    let line = |a: (f32, f32), b: (f32, f32)| {
        painter.line_segment([p(a.0, a.1), p(b.0, b.1)], s);
    };
    let poly = |pts: &[(f32, f32)], closed: bool| {
        let mut v: Vec<Pos2> = pts.iter().map(|&(x, y)| p(x, y)).collect();
        if closed && !v.is_empty() {
            v.push(v[0]);
        }
        painter.add(egui::Shape::line(v, s));
    };

    match kind {
        IconKind::Dashboard => {
            for &(ox, oy) in &[(-0.48, -0.48), (0.48, -0.48), (-0.48, 0.48), (0.48, 0.48)] {
                let c = p(ox, oy);
                let half = size * 0.16 * scale;
                painter.rect_stroke(
                    Rect::from_center_size(c, vec2(half * 2.0, half * 2.0)),
                    2.0,
                    s,
                    egui::StrokeKind::Middle,
                );
            }
        }
        IconKind::Trash => {
            line((-0.72, -0.48), (0.72, -0.48));
            poly(&[(-0.26, -0.48), (-0.26, -0.78), (0.26, -0.78), (0.26, -0.48)], false);
            poly(&[(-0.56, -0.48), (-0.46, 0.78), (0.46, 0.78), (0.56, -0.48)], false);
            line((-0.18, -0.14), (-0.15, 0.46));
            line((0.18, -0.14), (0.15, 0.46));
        }
        IconKind::Package => {
            poly(&[(0.0, -0.82), (0.76, -0.40), (0.76, 0.42), (0.0, 0.84), (-0.76, 0.42), (-0.76, -0.40)], true);
            line((-0.76, -0.40), (0.0, 0.02));
            line((0.76, -0.40), (0.0, 0.02));
            line((0.0, 0.02), (0.0, 0.84));
        }
        IconKind::Activity => {
            poly(&[(-0.88, 0.05), (-0.42, 0.05), (-0.20, -0.68), (0.20, 0.68), (0.44, 0.05), (0.88, 0.05)], false);
        }
        IconKind::Memory => {
            let rect = Rect::from_min_max(p(-0.82, -0.46), p(0.82, 0.36));
            painter.rect_stroke(rect, 2.0, s, egui::StrokeKind::Middle);
            for &x in &[-0.44, 0.0, 0.44] {
                let chip = Rect::from_center_size(p(x, -0.05), vec2(size * 0.14, size * 0.22));
                painter.rect_stroke(chip, 1.0, s, egui::StrokeKind::Middle);
            }
            for &x in &[-0.56, -0.20, 0.20, 0.56] {
                line((x, 0.36), (x, 0.70));
            }
        }
        IconKind::Download => {
            line((0.0, -0.76), (0.0, 0.36));
            poly(&[(-0.42, -0.04), (0.0, 0.38), (0.42, -0.04)], false);
            poly(&[(-0.76, 0.42), (-0.76, 0.74), (0.76, 0.74), (0.76, 0.42)], false);
        }
        IconKind::Search => {
            painter.circle_stroke(p(-0.14, -0.14), r * 0.56 * scale, s);
            line((0.28, 0.28), (0.78, 0.78));
        }
        IconKind::Shield => {
            poly(&[(0.0, -0.84), (0.68, -0.52), (0.64, 0.14), (0.0, 0.84), (-0.64, 0.14), (-0.68, -0.52)], true);
        }
        IconKind::ShieldCheck => {
            poly(&[(0.0, -0.84), (0.68, -0.52), (0.64, 0.14), (0.0, 0.84), (-0.64, 0.14), (-0.68, -0.52)], true);
            poly(&[(-0.28, 0.02), (-0.04, 0.26), (0.34, -0.20)], false);
        }
        IconKind::Sun => {
            painter.circle_stroke(p(0.0, 0.0), r * 0.36 * scale, s);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                let (sn, cs) = a.sin_cos();
                line((cs * 0.62, sn * 0.62), (cs * 0.88, sn * 0.88));
            }
        }
        IconKind::Moon => {
            poly(&[(0.18, -0.76), (-0.32, -0.56), (-0.64, -0.08), (-0.52, 0.46), (-0.06, 0.76), (0.50, 0.66), (0.74, 0.24), (0.28, 0.28), (-0.08, 0.0), (-0.04, -0.44), (0.18, -0.76)], false);
        }
        IconKind::Minus => {
            line((-0.58, 0.0), (0.58, 0.0));
        }
        IconKind::Maximize => {
            let rect = Rect::from_min_max(p(-0.54, -0.54), p(0.54, 0.54));
            painter.rect_stroke(rect, 1.5, s, egui::StrokeKind::Middle);
        }
        IconKind::Close => {
            line((-0.52, -0.52), (0.52, 0.52));
            line((0.52, -0.52), (-0.52, 0.52));
        }
        IconKind::Refresh => {
            let pts: Vec<Pos2> = (0..=14)
                .map(|i| {
                    let a = -0.4 + (i as f32 / 14.0) * 5.0;
                    p(a.cos() * 0.68, a.sin() * 0.68)
                })
                .collect();
            painter.add(egui::Shape::line(pts, s));
            poly(&[(0.42, -0.68), (0.72, -0.32), (0.34, -0.22)], false);
        }
        IconKind::Folder => {
            poly(&[(-0.80, -0.56), (-0.20, -0.56), (0.0, -0.34), (0.80, -0.34), (0.80, 0.66), (-0.80, 0.66)], true);
        }
        IconKind::File => {
            poly(&[(-0.56, -0.80), (0.18, -0.80), (0.56, -0.40), (0.56, 0.80), (-0.56, 0.80)], true);
            poly(&[(0.18, -0.80), (0.18, -0.40), (0.56, -0.40)], false);
        }
        IconKind::Key => {
            painter.circle_stroke(p(-0.36, 0.0), r * 0.36 * scale, s);
            line((0.0, 0.0), (0.82, 0.0));
            line((0.50, 0.0), (0.50, 0.34));
            line((0.78, 0.0), (0.78, 0.30));
        }
        IconKind::Sparkles => {
            poly(&[(0.0, -0.82), (0.20, -0.20), (0.82, 0.0), (0.20, 0.20), (0.0, 0.82), (-0.20, 0.20), (-0.82, 0.0), (-0.20, -0.20)], true);
        }
        IconKind::Play => {
            poly(&[(-0.42, -0.64), (0.64, 0.0), (-0.42, 0.64)], true);
        }
        IconKind::Pause => {
            line((-0.30, -0.60), (-0.30, 0.60));
            line((0.30, -0.60), (0.30, 0.60));
        }
        IconKind::Plus => {
            line((0.0, -0.62), (0.0, 0.62));
            line((-0.62, 0.0), (0.62, 0.0));
        }
        IconKind::ChevronRight => {
            poly(&[(-0.26, -0.52), (0.30, 0.0), (-0.26, 0.52)], false);
        }
        IconKind::ChevronDown => {
            poly(&[(-0.52, -0.26), (0.0, 0.30), (0.52, -0.26)], false);
        }
        IconKind::Copy => {
            let back = Rect::from_min_max(p(-0.22, -0.68), p(0.68, 0.28));
            painter.rect_stroke(back, 2.0, s, egui::StrokeKind::Middle);
            let front = Rect::from_min_max(p(-0.68, -0.22), p(0.22, 0.72));
            painter.rect_stroke(front, 2.0, s, egui::StrokeKind::Middle);
        }
        IconKind::Clipboard => {
            let body = Rect::from_min_max(p(-0.62, -0.54), p(0.62, 0.78));
            painter.rect_stroke(body, 2.0, s, egui::StrokeKind::Middle);
            let clip = Rect::from_min_max(p(-0.28, -0.78), p(0.28, -0.44));
            painter.rect_stroke(clip, 1.5, s, egui::StrokeKind::Middle);
        }
        IconKind::Globe => {
            painter.circle_stroke(p(0.0, 0.0), r * 0.76 * scale, s);
            line((-0.76, 0.0), (0.76, 0.0));
            poly(&[(0.0, -0.76), (0.34, -0.36), (0.34, 0.36), (0.0, 0.76), (-0.34, 0.36), (-0.34, -0.36)], true);
        }
        IconKind::Check => {
            poly(&[(-0.58, 0.04), (-0.14, 0.48), (0.62, -0.44)], false);
        }
        IconKind::Alert => {
            poly(&[(0.0, -0.78), (0.80, 0.68), (-0.80, 0.68)], true);
            line((0.0, -0.22), (0.0, 0.22));
            painter.circle_filled(p(0.0, 0.46), stroke_w * 0.7, color);
        }
        IconKind::Clock => {
            painter.circle_stroke(p(0.0, 0.0), r * 0.76 * scale, s);
            line((0.0, -0.42), (0.0, 0.06));
            line((0.0, 0.06), (0.36, 0.24));
        }
        IconKind::Thermometer => {
            line((0.0, -0.74), (0.0, 0.32));
            painter.circle_stroke(p(0.0, 0.48), r * 0.32 * scale, s);
            painter.circle_filled(p(0.0, 0.48), r * 0.14 * scale, color);
        }
        IconKind::HardDrive => {
            let rect = Rect::from_min_max(p(-0.80, -0.38), p(0.80, 0.56));
            painter.rect_stroke(rect, 2.5, s, egui::StrokeKind::Middle);
            line((-0.78, 0.16), (0.78, 0.16));
            painter.circle_filled(p(0.46, 0.36), stroke_w * 0.7, color);
        }
        IconKind::CheckCircle => {
            painter.circle_stroke(p(0.0, 0.0), r * 0.76 * scale, s);
            poly(&[(-0.34, 0.02), (-0.08, 0.28), (0.38, -0.24)], false);
        }
        IconKind::Power => {
            line((0.0, -0.78), (0.0, -0.10));
            let pts: Vec<Pos2> = (0..=16)
                .map(|i| {
                    let a = -0.9 + (i as f32 / 16.0) * 4.94;
                    p(a.cos() * 0.68, a.sin() * 0.68)
                })
                .collect();
            painter.add(egui::Shape::line(pts, s));
        }
        IconKind::ExternalLink => {
            poly(&[(0.20, -0.72), (0.72, -0.72), (0.72, -0.20)], false);
            line((-0.10, 0.10), (0.72, -0.72));
            poly(&[(-0.14, -0.54), (-0.70, -0.54), (-0.70, 0.70), (0.54, 0.70), (0.54, 0.14)], false);
        }
        IconKind::Info => {
            painter.circle_stroke(p(0.0, 0.0), r * 0.76 * scale, s);
            painter.circle_filled(p(0.0, -0.32), stroke_w * 0.7, color);
            line((0.0, -0.06), (0.0, 0.42));
        }
        IconKind::Scan => {
            poly(&[(-0.74, -0.34), (-0.74, -0.74), (-0.34, -0.74)], false);
            poly(&[(0.34, -0.74), (0.74, -0.74), (0.74, -0.34)], false);
            poly(&[(-0.74, 0.34), (-0.74, 0.74), (-0.34, 0.74)], false);
            poly(&[(0.34, 0.74), (0.74, 0.74), (0.74, 0.34)], false);
            line((-0.44, 0.0), (0.44, 0.0));
        }
    }
}
