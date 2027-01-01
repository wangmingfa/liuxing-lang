//! cpui-render 侧的参考场景：与 `packages/lxui/examples/png_demo/main.lx` 画同一张 160×120 帧。
//!
//! 用法：作为临时 Rust 可执行程序的主文件，`cpui_render` 路径依赖指向 cpui 仓库的
//! `crates/cpui-render`；运行时第一个参数为输出 PNG 路径（默认 `cpui_ref.png`）。

use cpui_render::{Color, FillRule, Frame, LineCap, LineJoin, Path, Rect, Renderer, StrokeStyle};

fn hex(r: u32, g: u32, b: u32, a: f32) -> Color {
    Color {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

fn main() {
    let out_path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "cpui_ref.png".to_string());
    let mut renderer = Renderer::offscreen(160.0, 120.0, 1.0, hex(24, 24, 32, 1.0))
        .expect("create offscreen renderer");
    renderer.draw(|frame: &mut Frame<'_>| {
        let clip = frame.bounds();

        // 整数对齐的纯色矩形
        frame.rect(Rect::new(8.0, 8.0, 40.0, 24.0), hex(200, 40, 60, 1.0));

        // 半透明矩形（source-over）
        frame.rect(
            Rect::new(80.0, 8.0, 40.0, 24.0),
            hex(255, 255, 255, 128.0 / 255.0),
        );

        // 圆角矩形
        frame.rounded(
            Rect::new(8.0, 44.0, 64.0, 32.0),
            10.0,
            hex(60, 160, 240, 1.0),
        );

        // 圆
        let mut circle = Path::new();
        circle.arc((116.0, 60.0), 18.0, 0.0, 360.0);
        circle.close();
        frame.fill_path(&circle, FillRule::NonZero, hex(70, 200, 120, 1.0), clip);

        // 圆头线段
        let mut line = Path::new();
        line.move_to(8.0, 94.0).line_to(152.0, 94.0);
        let style = StrokeStyle::new(4.0)
            .cap(LineCap::Round)
            .join(LineJoin::Round);
        frame.stroke_path(&line, style, hex(240, 220, 90, 1.0), clip);

        // 三角形路径填充
        let mut tri = Path::new();
        tri.move_to(112.0, 84.0)
            .line_to(148.0, 112.0)
            .line_to(76.0, 112.0)
            .close();
        frame.fill_path(&tri, FillRule::NonZero, hex(190, 110, 230, 1.0), clip);

        // 合成：半透明小图叠到右侧
        frame.rect(Rect::new(140.0, 4.0, 12.0, 12.0), hex(255, 220, 0, 0.5));
    });
    let snap = renderer
        .snapshot()
        .expect("offscreen renderer keeps its frame");
    let mut rgba = Vec::with_capacity(snap.pixels.len() * 4);
    for &p in &snap.pixels {
        rgba.push(((p >> 16) & 0xff) as u8);
        rgba.push(((p >> 8) & 0xff) as u8);
        rgba.push((p & 0xff) as u8);
        rgba.push(((p >> 24) & 0xff) as u8);
    }
    let png = cpui_render::png::encode(snap.width, snap.height, &rgba);
    std::fs::write(&out_path, &png).expect("write reference png");
    println!("cpui_ref={} ({}x{})", out_path, snap.width, snap.height);
}
