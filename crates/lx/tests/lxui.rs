//! `packages/lxui` 端到端回归：渲染核心（几何/颜色/位图/光栅/路径/PNG 编码）与框架骨架（Style/Theme/Id/Widget/布局求解）。

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in bytes {
        c ^= b as u32;
        for _ in 0..8 {
            if c & 1 != 0 {
                c = 0xEDB8_8320 ^ (c >> 1);
            } else {
                c >>= 1;
            }
        }
    }
    c ^ 0xFFFF_FFFF
}

#[test]
fn png_demo_renders_and_encodes_valid_png() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-demo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/png_demo/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "lxui demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "diff=1,2,1,1",
            "lxui=0.1.0",
            "frame=160x120",
            "png_bytes=913",
            "png_written=lxui_render.png",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let png = std::fs::read(dir.join("lxui_render.png")).unwrap();
    assert_eq!(png.len(), 913);
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    let mut pos = 8usize;
    let mut tags = Vec::new();
    while pos < png.len() {
        let len = u32::from_be_bytes(png[pos..pos + 4].try_into().unwrap()) as usize;
        let tag = &png[pos + 4..pos + 8];
        let data = &png[pos + 8..pos + 8 + len];
        let crc = u32::from_be_bytes(png[pos + 8 + len..pos + 12 + len].try_into().unwrap());
        assert_eq!(crc32(&png[pos + 4..pos + 8 + len]), crc, "chunk CRC 错误");
        if tag == b"IHDR" {
            assert_eq!(data.len(), 13);
            assert_eq!(u32::from_be_bytes(data[0..4].try_into().unwrap()), 160);
            assert_eq!(u32::from_be_bytes(data[4..8].try_into().unwrap()), 120);
            assert_eq!(data[8], 8, "位深");
            assert_eq!(data[9], 3, "调色板");
        }
        tags.push(String::from_utf8_lossy(tag).into_owned());
        pos += 12 + len;
    }
    assert_eq!(pos, png.len());
    assert_eq!(tags, vec!["IHDR", "PLTE", "IDAT", "IEND"]);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bmp_gif_demo_decodes_dimensions_and_pixels() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-bmp-gif-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/bmp_gif_demo/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "bmp/gif demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec!["bmp_dims=2x2", "bmp=ok", "gif_dims=2x2", "gif=ok"],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn jpeg_demo_decodes_baseline_fixtures() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-jpeg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/jpeg_demo/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "jpeg demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec!["jpeg_dims=8x8", "jpeg444=ok", "jpeg420=ok", "jpeg_bad=ok"],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn text_demo_grapheme_clusters_match_uax29_subset() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-text-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/text_demo/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "text demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    // 每簇打印码点数：验证切分边界（combiner/emoji ZWJ/RI/Hangul/CRLF 等），
    // 输出全 ASCII，避免把控制字符/组合符塞进断言。
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "lxui=0.1.0",
            "ascii=[1][1][1]",
            "ascii_n=3",
            "combining=[2][1]",
            "combining_n=2",
            "crlf=[1][2][1]",
            "crlf_n=3",
            "emoji_skin=[1][2][1]",
            "emoji_skin_n=3",
            "zwj_family=[5]",
            "zwj_family_n=1",
            "flags=[2][2]",
            "flags_n=2",
            "hangul=[2]",
            "hangul_n=1",
            "empty=",
            "empty_n=0",
            "prepend=[2]",
            "prepend_n=1",
            "zwj_extend=[4]",
            "zwj_extend_n=1",
            "ri_odd=[2][1]",
            "ri_odd_n=2",
            "multi_extend=[3]",
            "multi_extend_n=1",
            "double_crlf=[2][2]",
            "double_crlf_n=2",
            "count_abc=3",
            "count_family=1",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bidi_demo_matches_unicode_official_anchors() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-bidi-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/bidi_demo/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "bidi demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    // 锚点取自 Unicode 官方 BidiCharacterTest.txt（18.0）：strong/arabic/digit/nsm/
    // explicit/isolate/rtl 各例的 resolved levels 与视觉顺序，逐行断言。
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "strong_lv=[0 0 0 0 0 ]",
            "strong_order=[0 1 2 3 4 ]",
            "arabic_lv=[0 0 0 0 0 0 0 0 0 1 1 1 0 0 1 1 1 ]",
            "arabic_order=[0 1 2 3 4 5 6 7 8 11 10 9 12 13 16 15 14 ]",
            "digit_lv=[0 0 0 0 ]",
            "digit_order=[0 1 2 3 ]",
            "nsm_lv=[2 2 2 2 2 ]",
            "nsm_order=[0 1 2 3 4 ]",
            "explicit_lv=[x 2 x 4 x 2 6 2 x 4 x 2 x ]",
            "explicit_order=[1 3 5 6 7 9 11 ]",
            "isolate_lv=[1 1 x 1 1 ]",
            "isolate_order=[4 3 1 0 ]",
            "rtl_lv=[2 2 2 1 1 2 2 2 1 1 1 1 1 1 1 1 1 ]",
            "rtl_order=[16 15 14 13 12 11 10 9 8 5 6 7 4 3 0 1 2 ]",
            "str_ltr=abc",
        ],
        "stdout 不符合官方锚点\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn widget_demo_layout_group_constructors_print_expected_styles() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-widgets-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/widget_demo/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "widget demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    // 阶段 5 布局组 16 个构造函数 + separator/spacer：direction/gap/wrap/columns/both_axes 逐行断言。
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "row_dir=Row row_gap=8 row_wrap=false row_cols=0 row_both=false",
            "column_dir=Column column_gap=8 column_wrap=false column_cols=0 column_both=false",
            "flow_dir=Row flow_gap=8 flow_wrap=true flow_cols=0 flow_both=false",
            "grid_dir=Row grid_gap=8 grid_wrap=true grid_cols=3 grid_both=false",
            "grid_cols_dir=Row grid_cols_gap=0 grid_cols_wrap=true grid_cols_cols=3 grid_cols_both=false",
            "stack_dir=Stack stack_gap=0 stack_wrap=false stack_cols=0 stack_both=false",
            "card_dir=Column card_gap=8 card_wrap=false card_cols=0 card_both=false",
            "scroll_dir=Column scroll_gap=0 scroll_wrap=false scroll_cols=0 scroll_both=true",
            "overlay_dir=Column overlay_gap=0 overlay_wrap=false overlay_cols=0 overlay_both=false",
            "resizable_dir=Column resizable_gap=0 resizable_wrap=false resizable_cols=0 resizable_both=false",
            "available_width_dir=Column available_width_gap=0 available_width_wrap=false available_width_cols=0 available_width_both=false",
            "segmented_dir=Row segmented_gap=0 segmented_wrap=false segmented_cols=0 segmented_both=false",
            "steps_dir=Column steps_gap=0 steps_wrap=false steps_cols=0 steps_both=false",
            "breadcrumb_dir=Row breadcrumb_gap=8 breadcrumb_wrap=false breadcrumb_cols=0 breadcrumb_both=false",
            "sep_ok",
            "spacer_w=Fixed spacer_h=Fixed",
            "row_kind=68",
            "column_kind=69",
            "flow_kind=70",
            "grid_kind=71",
            "stack_kind=72",
            "card_kind=73",
            "scroll_kind=74",
            "overlay_kind=75",
            "resizable_kind=57",
            "available_width_kind=58",
            "segmented_kind=59",
            "steps_kind=60",
            "breadcrumb_kind=61",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn text_widget_demo_display_group_constructors_print_expected_contents() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-text-widgets-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/text_widget_demo/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "text widget demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    // 阶段 5 第二批文本与展示组 12 个构造函数（text/image 已存在保留）：
    // 内容类型与关键参数逐行断言。
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "heading_text=Hello",
            "title_text=Title",
            "icon_src=save",
            "avatar_src=me.png",
            "badge_text=New",
            "badge_kind=26",
            "alert_text=Disk full",
            "alert_kind=27",
            "kbd_text=Ctrl+C",
            "kbd_kind=28",
            "skeleton_w=Fixed Fixed kind=13",
            "spinner_size=Fixed kind=12",
            "progress=70/100 kind=11",
            "empty_text=No items",
            "empty_kind=29",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn input_widget_demo_control_group_constructors_print_expected_contents() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-input-widgets-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/input_widget_demo/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "input widget demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    // 阶段 5 第三批输入与控件组 23 个构造函数（check/radio/switch 已存在保留）：
    // 内容类型与关键参数逐行断言。
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "button_label=Save",
            "button_kind=24",
            "toggle_label=On",
            "toggle_kind=25",
            "toggle_group_children=1",
            "toggle_group_kind=62",
            "checkbox_ok",
            "radio_group_children=1",
            "radio_group_kind=63",
            "slider_w=Fixed",
            "slider_kind=9",
            "range_slider_w=Fixed",
            "range_slider_kind=10",
            "color_picker_w=Fixed",
            "color_picker_kind=14",
            "number_input=0",
            "number_input_kind=20",
            "text_input=name",
            "text_input_kind=18",
            "textarea=body",
            "textarea_kind=19",
            "select=opt",
            "select_kind=21",
            "combobox=pick",
            "combobox_kind=22",
            "date_picker_w=Fixed",
            "date_picker_kind=15",
            "date_range_picker_w=Fixed",
            "date_range_picker_kind=16",
            "calendar_w=Fixed",
            "calendar_kind=17",
            "time_input=12:00",
            "time_input_kind=23",
            "tabs_children=1",
            "tabs_kind=64",
            "sidebar_item=Home",
            "sidebar_item_kind=36",
            "sidebar_item_active=Home",
            "collapsible_children=1",
            "collapsible_kind=65",
            "accordion_children=1",
            "accordion_kind=66",
            "form_children=1",
            "form_kind=67",
            "field_children=1",
            "field_label=Name",
            "field_kind=37",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn overlay_widget_demo_menu_group_constructors_print_expected_contents() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-overlay-widgets-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/overlay_widget_demo/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "overlay widget demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    // 阶段 5 第四批浮层与菜单组 17 个构造函数：内容类型与关键参数逐行断言。
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "popover_children=1",
            "popover_kind=48",
            "popover_arrow_kind=48",
            "dialog_children=1",
            "dialog_title=Confirm",
            "dialog_kind=38",
            "alert_dialog_children=1",
            "alert_dialog_title=Warn",
            "alert_dialog_kind=39",
            "sheet_children=1",
            "sheet_kind=49",
            "drawer_children=1",
            "drawer_kind=50",
            "drawer_side=left",
            "dropdown_menu_children=1",
            "dropdown_menu_kind=51",
            "context_menu_children=1",
            "context_menu_kind=52",
            "menu_bar_children=1",
            "menu_bar_kind=53",
            "menu_children=1",
            "menu_kind=54",
            "menu_item=Open",
            "menu_item_kind=30",
            "submenu=More",
            "submenu_kind=31",
            "menu_label=File",
            "menu_label_kind=32",
            "menu_separator_ok",
            "menu_separator_kind=33",
            "toast=Saved",
            "toast_kind=34",
            "tooltip=Click here",
            "tooltip_kind=35",
            "hover_card_children=1",
            "hover_card_kind=55",
            "floating_panel_children=1",
            "floating_panel_kind=56",
            "floating_panel_title=Panel",
            "floating_panel_title_kind=56",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn data_widget_demo_data_group_constructors_print_expected_contents() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-data-widgets-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/data_widget_demo/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "data widget demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    // 阶段 5 第五批数据组 8 个构造函数：子节点数与方向逐行断言。
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "list_children=2 list_dir=Column",
            "keyed_list_children=2",
            "table_children=2",
            "table_column_children=2",
            "tree_children=2",
            "tree_item_children=2",
            "pagination_children=2 pagination_dir=Row",
            "description_list_children=2",
            "list_kind=40",
            "keyed_list_kind=41",
            "table_kind=42",
            "table_column_kind=43",
            "tree_kind=44",
            "tree_item_kind=45",
            "pagination_kind=46",
            "description_list_kind=47",
            "table_column_title=Name",
            "tree_item_label=Root",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn custom_widget_demo_self_draw_group_constructors_print_expected_contents() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-custom-widgets-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/custom_widget_demo/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "custom widget demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    // 阶段 5 第六批自定义绘制组：canvas/painter 新增，custom 已存在保留。
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "canvas_w=Fixed canvas_h=Fixed",
            "painter_w=Fixed painter_h=Fixed",
            "custom_key=42",
            "painter_selfdraw=true",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn gallery_demo_six_groups_widgets_layout_and_prints_expected_rects() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-gallery-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/gallery/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "gallery demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    // gallery 用六组 widget 构造函数搭 UI 树（布局/文本/输入/浮层/数据/自绘），
    // layout 求解后打印节点数与根矩形。
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec!["gallery_nodes=27", "root=320x480",],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn hello_demo_minimal_ui_layouts_and_prints_expected_rects() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-hello-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/hello/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "hello demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    // hello 最小 UI 树：column + heading + text，layout 求解后打印节点数与根矩形。
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec!["hello_nodes=3", "root=320x200",],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn catalog_demo_component_catalog_layouts_and_prints_expected_rects() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-catalog-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/catalog/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "catalog demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    // catalog 组件目录：六组各一类，layout 求解后打印节点数与根矩形。
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec!["catalog_nodes=26", "root=320x480",],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn list_demo_data_list_layouts_and_prints_expected_rects() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-list-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/list/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "list demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    // list 列表示例：list/tree/table，layout 求解后打印节点数与根矩形。
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec!["list_nodes=20", "root=320x480",],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn canvas_demo_self_draw_layouts_and_prints_expected_rects() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-canvas-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/canvas/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "canvas demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    // canvas 画布示例：canvas/painter/custom，layout 求解后打印节点数与根矩形。
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec!["canvas_nodes=5", "root=320x480",],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn icons_demo_icon_grid_layouts_and_prints_expected_rects() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-icons-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/icons/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "icons demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "icons_nodes=9",
            "root=320x120",
            "table=count=326|check=36|arrow=12|shield=243|log_in=175|code=54|nope=-1|home=true|png=false|paths=1|none=true",
            "paint=0,0,0,255|0,0,0,255|255,255,255,255",
            "paint_new=0,0,0,255|255,255,255,255",
            "paint_x=0,0,0,255|255,255,255,255",
            "render=24,24,27,255|255,255,255,255|109,109,118,255",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn theme_demo_light_dark_layouts_and_prints_expected_rects() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-theme-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/theme/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "theme demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec!["theme_nodes=9", "root=320x200"],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn windows_demo_dialogs_layouts_and_prints_expected_rects() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-windows-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/windows/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "windows demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec!["windows_nodes=10", "root=320x240"],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn overlay_demo_floating_layouts_and_prints_expected_rects() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-overlay-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/overlay/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "overlay demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec!["overlay_nodes=6", "root=320x160"],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn i18n_demo_locale_plural_message_table_and_layouts() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-i18n-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/i18n/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "i18n demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "lang(en-US)=en/region=US",
            "lang(zh-Hans-CN)=zh/region=CN",
            "lang(fr)=fr/region=",
            "plural(en,1)=one plural(en,2)=other",
            "plural(zh,1)=other plural(zh,2)=other",
            "plural(fr,0)=one plural(fr,1)=one plural(fr,2)=other",
            "plural(ru,1)=one plural(ru,3)=few plural(ru,11)=many",
            "plural(pl,1)=one plural(pl,3)=few plural(pl,5)=many",
            "plural(cs,1)=one plural(cs,3)=few plural(cs,5)=other",
            "plural(ar,0)=zero plural(ar,1)=one plural(ar,2)=two plural(ar,3)=few plural(ar,11)=many plural(ar,100)=other",
            "t(en-US,greeting)=Hello, Alice!",
            "t(ru,greeting)=Privet, Alice!",
            "t(zh-CN,greeting)=Hello, Alice!",
            "t(missing-key)=no.such.key",
            "tn(en,3)=3 items",
            "tn(ru,1)=3 element",
            "tn(ru,3)=3 elementa",
            "tn(ru,11)=3 elementov",
            "tn(ar,0)=no items",
            "tn(ar,2)=two items",
            "i18n_nodes=5",
            "root=320x160",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dsl_demo_declarative_tags_bindings_and_layouts() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-dsl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/dsl/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "dsl demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "[5]",
            "  [0] Profile",
            "  [2]",
            "    [0] Hello, Alice",
            "    [0] Admin",
            "  [2]",
            "    [0] Save",
            "    [0] Cancel",
            "  [0]",
            "  [2]",
            "    [0]",
            "    [0]",
            "page_roots=1",
            "list_children=2",
            "spread_roots=2",
            "nodes=12",
            "root=320x200",
            "dsl image fit=true sampling=true default=true",
            "dsl style dir=row w=true h=true pad=6/4 gap=2 abs=true pos=10,20 off=1,2 rad=6 bg=true clip=true fw=600 ff=1 kids=2",
            "dsl style boxed w=true rad=4 icon=true color=true",
            "dsl style_escape dir=row w=true pl=7 pt=3",
            "dsl style_tags button=true/true input=true radio=true",
            "dsl canvas on_paint=true w=true bg=true rad=3",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn linebreak_demo_uax14_rules_and_rich_text_wrap() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-linebreak-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/linebreak_demo/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "linebreak demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    // 类归属 + 规则真值（已对拍官方 LineBreakTest 高一致锚点）+ 断行数 + 装箱 + 富文本。
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "lxui=0.1.0",
            "cls_A=17",
            "cls_space=4",
            "cls_dot=12",
            "cls_9=21",
            "cls_han=19",
            "cls_lf=2",
            "cls_comb=23",
            "r_AL_AL=false",
            "r_AL_SP=false",
            "r_SP_AL=true",
            "r_ID_ID=true",
            "r_NU_NS=false",
            "breaks_hi_there=1",
            "breaks_han=3",
            "breaks_nospace=0",
            "first_break_off=3",
            "wrap_words_n=2",
            "wrap_words_0_chars=6",
            "wrap_words_1_chars=5",
            "wrap_nospace_n=2",
            "wrap_nospace_0_chars=3",
            "wrap_nospace_1_chars=3",
            "wrap_han_n=2",
            "wrap_han_0_chars=2",
            "wrap_han_1_chars=2",
            "rich_text_nl=12",
            "rich_text_has_nl=true",
            "dsl_rich_has_nl=true",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn framework_demo_layouts_and_prints_expected_rects() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-framework-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/framework_demo/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "framework demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "accent=37,99,235",
            "dark_accent=59,130,246",
            "theme_custom=255,36,48",
            "style_ok=true",
            "id_root=11400714819323198485",
            "root=200x120",
            "header=8,8,184,20",
            "h1=8,13,20,10",
            "h2=32,13,126,10",
            "h3=162,13,30,10",
            "body=8,34,184,78",
            "left=8,34,90,78",
            "right=102,34,90,78",
            "ids_found=true",
            "render_ok=true",
            "grid=5,5,44,10",
            "grid_span=5,19,92,10",
            "grid_wrap=101,19,44,10",
            "overlay=126,46,20,10",
            "pairs=10,10,12,50,64,246",
            "pairs_stacked=120,28,60,16,120",
            "below=10,44,80,30,60",
            "float=340,260,160,130,200,100,0,80",
            "pin=186,14,14,96",
            "scroll=-30,-8,50,42",
            "scroll_scaled=-15,7",
            "breaks=48,52,18,100",
            "baseline=20,0,5",
            "wrap_leaf=80,50",
            "ihit=1 ihover=1,1",
            "iclick=1,1,1,1,1",
            "idbl=1,2",
            "isec=1,1",
            "iwheel=1",
            "ikey=1,1,1",
            "itab=1,true iresp=1,1,1,1",
            "istable=2,2,1",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// 阶段 2 shaping（§7.21）：HarfBuzz FFI 对真实字体做字形 shaping。
/// 依赖 macOS 系统字体 Geneva + 本机 brew 的 libharfbuzz；缺任一项则跳过（CI 非 mac
/// 或没装 brew 时不应红）。有依赖时断言结构性事实，不断言字体私有的 gid/宽度数值。
#[test]
fn shaping_demo_harfbuzz_glyphs_and_ligatures() {
    let root = repo_root();
    let font = "/System/Library/Fonts/Geneva.ttf";
    if !std::path::Path::new(font).exists() {
        eprintln!("跳过：本机无 Geneva.ttf（shaping demo 需要真实字体）");
        return;
    }

    let dir = std::env::temp_dir().join(format!("lx-lxui-shaping-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/shaping_demo/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    if !out.status.success() {
        let all = format!("{stdout}\n{stderr}");
        if all.contains("harfbuzz")
            || all.contains("ld:")
            || all.contains("undefined")
            || all.contains("cannot find")
        {
            eprintln!(
                "跳过：本机无 libharfbuzz 或头文件（shaping demo 需 brew install harfbuzz）\n{all}"
            );
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        panic!("shaping demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}");
    }

    let lines: Vec<&str> = stdout.lines().collect();
    let field = |label: &str, key: &str| -> String {
        let line = lines
            .iter()
            .find(|l| l.starts_with(&format!("s={label} ")) && l.contains(key));
        let line = match line {
            Some(v) => *v,
            None => panic!("缺行 s={label} ... {key}\n{stdout}"),
        };
        let tok = line
            .split_whitespace()
            .find(|t| t.starts_with(&format!("{key}=")));
        match tok {
            Some(v) => v.split_once('=').unwrap().1.to_string(),
            None => panic!("缺字段 {key} @ {line}"),
        }
    };

    let fi_chars: usize = field("fi", "chars").parse().unwrap();
    let fi_glyphs: usize = field("fi", "glyphs").parse().unwrap();
    assert_eq!(fi_chars, 2);
    assert!(
        fi_glyphs >= 1 && fi_glyphs < fi_chars,
        "fi 应合字: chars={fi_chars} glyphs={fi_glyphs}\n{stdout}"
    );
    assert_eq!(field("fi", "lig"), "true");
    assert_eq!(field("fi", "nonneg"), "true");
    assert_eq!(field("fi", "cluster_ok"), "true");

    let off_chars: usize = field("office", "chars").parse().unwrap();
    let off_glyphs: usize = field("office", "glyphs").parse().unwrap();
    assert_eq!(off_chars, 6);
    assert!(
        off_glyphs < off_chars,
        "office 应合字: chars={off_chars} glyphs={off_glyphs}\n{stdout}"
    );
    assert_eq!(field("office", "lig"), "true");

    assert_eq!(field("hello", "chars"), "5");
    assert_eq!(field("hello", "glyphs"), "5");
    assert_eq!(field("hello", "lig"), "false");
    let hello_w: i64 = field("hello", "width").parse().unwrap();
    assert!(hello_w > 0, "hello 宽度应 > 0: {hello_w}\n{stdout}");
    assert_eq!(field("hello", "nonneg"), "true");

    assert_eq!(field("missing", "glyphs"), "0");

    let _ = std::fs::remove_dir_all(&dir);
}

/// P11 无障碍语义层：Widget 值树 → extract_accessibility → 扁平 A11yNode 树。
/// 验证角色推断、显式覆盖、标签提取、状态推断、装饰性跳过、嵌套索引。
#[test]
fn accessibility_demo_role_inference_and_tree() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-a11y-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/accessibility_demo/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "accessibility demo 失败\nstdout:\n{stdout}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let lines: Vec<&str> = stdout.lines().collect();
    let field = |label: &str, key: &str| -> String {
        let line = lines
            .iter()
            .find(|l| l.starts_with(&format!("s={label} ")) && l.contains(key));
        let line = match line {
            Some(v) => *v,
            None => panic!("缺行 s={label} ... {key}\n{stdout}"),
        };
        let tok = line
            .split_whitespace()
            .find(|t| t.starts_with(&format!("{key}=")));
        match tok {
            Some(v) => v.split_once('=').unwrap().1.to_string(),
            None => panic!("缺字段 {key} @ {line}"),
        }
    };

    // 文本 → ROLE_TEXT(0)
    assert_eq!(field("text", "nodes"), "1");
    assert_eq!(field("text", "role"), "0");
    assert_eq!(field("text", "label"), "Hello");

    // 按钮 → ROLE_BUTTON(1)（显式覆盖）
    assert_eq!(field("button", "role"), "1");
    assert_eq!(field("button", "label"), "Save");

    // 复选框 → ROLE_CHECKBOX(2)，checked=true
    assert_eq!(field("checkbox", "role"), "2");
    assert_eq!(field("checkbox", "checked"), "true");

    // 开关 → ROLE_SWITCH(4)，on=true
    assert_eq!(field("switch", "role"), "4");
    assert_eq!(field("switch", "checked"), "true");

    // 容器 → ROLE_CONTAINER(7)，2 节点，1 直接子节点
    assert_eq!(field("container", "nodes"), "2");
    assert_eq!(field("container", "role"), "7");
    assert_eq!(field("container", "children"), "1");

    // 装饰性 Rule 被跳过：0 节点
    assert_eq!(field("rule", "nodes"), "0");

    // 嵌套：4 节点，根 2 直接子节点，内层 1 直接子节点
    assert_eq!(field("nested", "nodes"), "4");
    assert_eq!(field("nested", "root_children"), "2");
    assert_eq!(field("nested", "inner_children"), "1");

    // focusable 状态
    assert_eq!(field("focusable", "focusable"), "true");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn paint_demo_renders_boxes_gradients_controls_clip_opacity_scale_scroll() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-paint-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/paint_demo/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .arg("--")
        .arg(root.join("packages/lxui/examples/paint_demo/fixture_rgba.png"))
        .arg(root.join("packages/lxui/examples/paint_demo/fixture_gray.png"))
        .arg(root.join("packages/lxui/examples/paint_demo/fixture_palette.png"))
        .arg(root.join("packages/lxui/examples/paint_demo/fixture_rgba16.png"))
        .arg(root.join("packages/lxui/examples/paint_demo/fixture_trns_palette.png"))
        .arg(root.join("packages/lxui/examples/paint_demo/fixture_trns_rgb.png"))
        .arg(root.join("packages/lxui/examples/paint_demo/fixture_adam7.png"))
        .arg(root.join("packages/lxui/examples/paint_demo/fixture_gray4.png"))
        .arg(root.join("packages/lxui/examples/paint_demo/fixture_palette2.png"))
        .arg(root.join("packages/lxui/examples/paint_demo/fixture_gray1_adam7.png"))
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "paint demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    // 绘制通道：背景/圆角/边框/焦点环/阴影/渐变/控件主题色/Rule/占位/clip/opacity/scale/scroll 逐行断言。
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "box=200,40,60,255|20,20,20,255|0,120,255,255|255,255,255,255|200,40,60,255",
            "shadow=0,0,0,255|255,255,255,255|0,0,0,255",
            "gradient=196,42,64,255|99,80,159,255|4,118,251,255|249,252,255,255|19,130,255,255",
            "controls=207,221,251,255|255,255,255,255|201,216,250,255|37,99,235,255|255,255,255,255|37,99,235,255",
            "rule=100,100,100,255|37,99,235,255|244,244,245,255|255,255,255,255",
            "clip=200,40,60,255|200,40,60,255|255,255,255,255|255,255,255,255",
            "opacity=228,148,158,255|128,128,128,255|255,255,255,255",
            "scale=100x60|200,40,60,255|255,255,255,255",
            "scroll=200,40,60,255|0,120,255,255|255,255,255,255",
            "content=155|109,109,118,255|244,244,245,255|244,244,245,255",
            "direct=0,120,255,255|255,255,255,255|2",
            "progress=37,99,235,255|244,244,245,255",
            "spinner=37,99,235,255|244,244,245,255",
            "skeleton=244,244,245,255|250,250,251,255",
            "slider=37,99,235,255|244,244,245,255|255,255,255,255|37,99,235,255|244,244,245,255|255,255,255,255",
            "picker=200,40,60,255|228,228,231,255",
            "date=109,109,118,255|214,214,219,255|37,99,235,255",
            "range=37,99,235,255|244,244,245,255",
            "calendar=37,99,235,255|244,244,245,255|255,255,255,255",
            "input=228,228,231,255|255,255,255,255|24,24,27,255|109,109,118,255",
            "number=176,176,181,255",
            "select=242,242,243,255|140,140,147,255",
            "combobox=140,140,147,255",
            "time=113,113,122,255|146,146,152,255",
            "button=37,99,235,255|244,244,245,255|228,228,231,255",
            "toggle=220,230,252,255|255,255,255,255|229,229,232,255",
            "badge=200,40,60,255",
            "alert=220,38,38,255",
            "kbd=244,244,245,255|228,228,231,255",
            "empty=255,255,255,255|425",
            "menu_item=255,255,255,255|255,255,255,255",
            "submenu=121,121,129,255|24,24,27,255",
            "menu_label=127,127,135,255",
            "menu_separator=228,228,231,255",
            "toast=51,51,56,255|51,51,56,255",
            "tooltip=38,38,46,255|38,38,46,255",
            "sidebar=255,255,255,255|37,99,235,255|24,24,27,255",
            "field=182,182,187,255|228,228,231,255|109,109,118,255",
            "dialog=24,24,27,255|37,99,235,255|37,99,235,255",
            "alert_dialog=24,24,27,255|244,244,245,255|244,244,245,255",
            "list=255,255,255,255|242,242,243,255",
            "keyed_list=242,242,243,255",
            "table=228,228,231,255|242,242,243,255|255,255,255,255",
            "table_column=109,109,118,255|255,255,255,255",
            "tree=242,242,243,255|176,176,181,255|197,197,198,255",
            "pagination=109,109,118,255",
            "description_list=255,255,255,255|242,242,243,255",
            "popover=228,228,231,255|196,196,204,255",
            "sheet=228,228,231,255|196,196,204,255",
            "drawer=196,196,204,255|228,228,231,255",
            "dropdown_menu=228,228,231,255|255,255,255,255",
            "context_menu=228,228,231,255|255,255,255,255",
            "menu_bar=228,228,231,255|255,255,255,255",
            "menu=228,228,231,255|255,255,255,255",
            "hover_card=228,228,231,255|255,255,255,255",
            "floating_panel=228,228,231,255|228,228,231,255|24,24,27,255|255,255,255,255",
            "resizable=196,196,204,255|255,255,255,255",
            "available_width=228,228,231,255|228,228,231,255|255,255,255,255",
            "segmented=228,228,231,255|242,242,243,255|255,255,255,255",
            "steps=242,242,243,255|255,255,255,255",
            "breadcrumb=176,176,181,255|255,255,255,255",
            "toggle_group=228,228,231,255|242,242,243,255",
            "radio_group=228,228,231,255|255,255,255,255",
            "tabs=228,228,231,255|255,255,255,255",
            "collapsible=228,228,231,255|255,255,255,255",
            "accordion=228,228,231,255|242,242,243,255|255,255,255,255",
            "form=228,228,231,255|255,255,255,255",
            "border_styles=0,0,0,255|255,255,255,255|0,0,0,255|255,255,255,255|24,24,24,255",
            "layout_widgets=228,228,231,255|255,255,255,255|228,228,231,255|196,196,204,255|196,196,204,255",
            "png_decode=4,5|10,20,30,255|0,255,0,255|128,64,32,128|255,255,255,255|0,0,0,0|0,0,0,255|64,64,64,255|255,0,0,255|0,255,0,255",
            "image_paint=10,20,30,255|40,50,60,255|255,0,0,255|255,255,255,255|10,11,12,255|244,244,245,255",
            "image_fit=255,255,255,255|10,20,30,255|255,255,255,255|10,20,30,255|1,2,3,255|255,255,255,255|0,0,0,255|255,255,255,255|128,128,128,255|64,64,64,255",
            "png_decode2=18,86,154,255|254,128,1,255|255,0,128,255|0,0,0,0|255,0,0,128|0,0,0,0|0,0,0,0|40,50,60,255|10,20,31,255|0,0,0,255|120,0,40,255|0,120,40,255|30,30,20,255|90,150,80,255|210,210,140,255|true",
            "png_decode3=0,0,0,0|85,85,85,255|170,170,170,255|255,255,255,255|255,255,255,255|0,0,0,0|255,0,0,255|0,255,0,128|0,0,0,0|255,255,255,255|0,0,0,0|0,255,0,128|255,255,255,255",
            "image_scale=112,112,112,255|64,64,64,255|191,255,191,255|127,255,127,255",
            "png_encode=true|200,100,50,255|10,20,30,128|10,20,30,128",
            "png_color=0|2|3|128,128,128,255|200,100,50,255",
            "png_palette=3|116|10,20,30,128|200,40,60,255",
            "png_bitdepth=1|2|4|1|2|10,20,30,128|255,255,0,255",
            "png_grayalpha=8|4|100,100,100,128|200,200,200,255",
            "image_bicubic=112,112,112,255|194,166,116,255|215,255,215,255|197,170,124,255",
            "image_lanczos=112,112,112,255|190,162,108,255|234,255,234,255",
            "image_tile=10,20,30,255|10,20,30,255|40,50,60,255|10,20,30,255|255,0,0,255|64,192,128,255|64,192,128,255|255,255,255,255|255,255,255,255",
            "image_align=10,20,30,255|255,255,255,255|10,20,30,255|255,0,0,255|70,80,90,255|10,20,30,255",
            "image_linear=209,175,124,255|197,170,124,255",
            "image_area=87,42,22,255|33,90,96,255|132,138,93,255|155,100,73,255|119,129,101,255|184,191,159,255",
            "image_tilemirror=10,20,30,255|100,110,120,255|70,80,90,255|10,20,30,255|0,0,0,255|1,2,3,255",
            "png_decode3b=0,0,0,255|255,255,255,255|0,0,0,255|255,255,255,255|255,255,255,255|0,0,0,255|255,255,255,255|0,0,0,255|255,255,255,255",
            "png_idat=true|true|5,57,28,255|40,180,192,255",
            "png_quantize=3|16|28,28,28,255|220,220,220,255",
            "png_16bit=16|2|10,20,30,255|200,100,50,255|4|100,100,100,128",
            "glyph_raster=true|1|false|false|0,0,0,255|255,255,255,255|0",
            "image_mipmap=84,86,41,255|104,106,103,255|99,77,59,255|111,118,105,255|100,97,77,255",
            "image_cache=1|1|10,20,30,255",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn font_demo_bitmap_glyphs_metrics_and_paint_text() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-font-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/font_demo/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "font demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    // 内置 8×8 点阵字体：字形位/度量/paint 真实字形/换行折行/line_clamp/非 ASCII 回退/scale=2 逐行断言。
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "glyph=14411570347187724|6755502926871576|true|false",
            "metrics=48|24|96|3",
            "render=0,0,0,255|255,255,255,255|0,0,0,255|0,0,0,255",
            "wrap=255,255,255,255|0,0,0,255|255,255,255,255|0,0,0,255",
            "clamp=0,0,0,255|255,255,255,255|255,255,255,255",
            "fallback=0,0,0,255|255,255,255,255",
            "scale=160x120|0,0,0,255|255,255,255,255",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn frame_demo_element_assertions_and_snapshot() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-frame-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/frame_demo/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "frame demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    // 测试 harness：element 断言（节点/文本/key/种类/交互标记/深度/布局矩形）+ 快照编解码/diff/文件三态逐行断言。
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "tree=nodes=10|texts=3|hello=1|world=1|missing=0|has=true",
            "kinds=box=2|text=3|rule=1|check=1|image=1",
            "flags=focusable=1|closable=1|clickable=1|depth=3",
            "keys=1:1|2:1|3:1|10:1|99:0|has3=true",
            "layout=nodes=10|root=0,0,160,120|node1=8,8,80,16|oob=none",
            "snap=header=LXSNAP 1|size=160 120",
            "roundtrip=ok=true|same=true|diff=0|bad=true",
            "file=missing=true|wrote=true|match=true|matches=true|read=true",
            "mismatch=changed=1|maxd=255|first=5,5",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );
    assert!(dir.join("frame_demo.snap").exists(), "快照文件未写出");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn textlayout_demo_pixel_wrap_bidi_and_align() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-textlayout-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/textlayout_demo/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "textlayout demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    // 文本排版接入绘制：UAX#14 像素折行 / 硬切 / 换行空段落 / bidi 视觉顺序 / 对齐与混排绘制逐行断言。
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "wrap=2|3|18|3|12|1|30",
            "hard=2|2|12|2|12",
            "newline=3|6|0|6|2|0",
            "bidi=0,1,2|2,1,0|0,2,1,3",
            "align=0,0,0,255|0,0,0,255|0,0,0,255",
            "bidi_paint=0,0,0,255|0,0,0,255|255,255,255,255|0,0,0,255",
            "wrap_paint=0,0,0,255|128,128,128,255|255,255,255,255",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stage8_demo_ports_cpui_layout_model_assertions() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-stage8-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/stage8_demo/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "stage8 demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    // 阶段 8 测试移植第一批：cpui layout_model.rs 断言（stack 角对齐/aspect_ratio/
    // baseline/self_end/layout_priority/grid col_span/offset/stack 遮挡）逐行断言。
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "stack_corner avatar=0,0,40,40 badge=24,0,16,16",
            "aspect=320,180",
            "baseline title=0,0,58,24 note=66,7,36,14",
            "self_end left=0 right=260,320",
            "priority name=192 path=0 sum=200",
            "grid_span wide=0,0,196 one=206,93 last=0,30,300",
            "offset avatar=0,0,40 badge=30,-6,46",
            "shadow_pos inside=true corner=0 opposite=true",
            "shadow_neg left=0 up=0 shrink=true",
            "shadow_legacy down=0 right=true",
            "shadow_collapsed=true",
            "shadow_clear alpha=true",
            "shadow_clear spread=true",
            "occlude corner=true cover=true",
            "damaged first=true settled=0 repaint=false alpha=0 spread=0 visible=true",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stage8_layout_ports_cpui_build_time_layout_assertions() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-stage8-layout-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/stage8_layout/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "stage8 layout demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    // 阶段 8 测试移植第五批：cpui layout_model.rs 的网格权重/available_width/表格高度上限断言。
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "grid_fixed w=100,200,100 h=100,30 y=110 span=310,200",
            "grid_fit w=100,200,100 h=20,25",
            "avail first=180 passes=2 builds=2,3 col=true,true",
            "avail resize=340 row=true,true",
            "table rows3=84 rows100=240",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stage8_theme_ports_cpui_theme_token_assertions() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-stage8-theme-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/stage8_theme/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "stage8 theme demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    // 阶段 8 测试移植第二批：cpui theme.rs 的 token 派生/字号/圆角/compact/text_scale/
    // switch 拇指颜色断言逐行核对。
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "accent_derived fg=true ring=true hover=true",
            "accent_dark fg=true",
            "font_standard 14,12,18,24|24,32,40,28",
            "font_mac 13,11,17,22|24,32,40,28",
            "font_big 16,14,21,27|28,36,46,32",
            "radius soft=6,9,15 square=0 custom=12",
            "compact 22,28,36,24,6,14",
            "danger light=true dark=true order=true distinct=true",
            "text_scale font=21 h=40 size20=27 size12=18 back=14",
            "text_scale_compact font=21 h=36",
            "text_scale_clamp lo=0.5 hi=3",
            "text_scale_replace=true",
            "switch_off=true",
            "switch_on=true",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stage8_theme_runtime_ports_cpui_theme_runtime_assertions() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!(
        "lx-lxui-stage8-theme-runtime-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/stage8_theme_runtime/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "stage8 theme runtime demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    // 阶段 8 测试移植第十三批：cpui theme.rs 的运行时主题断言逐行核对。
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "appearance_selects sys_dark=true dark=true",
            "appearance_selects light=true",
            "appearance_selects dark=true",
            "appearance_selects system=dark",
            "appearance_selects sys_dark=false light=true",
            "appearance_single ignores=true",
            "appearance_anim start_light=true mid=true end_dark=true animating=false",
            "controls_theme 24,32,40,32,24,32,32,32",
            "controls_compact 22,28,36,28,22,28,28,28",
            "system_scale font=21 h=40 controls=32,40,48,40,32,40,40,40",
            "fixed_scale font=14 h=32",
            "system_again font=21",
            "scoped_theme h=32,28 colors=true,true",
            "painter_hover inside=true outside=false",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stage8_theme_rebuild_ports_cpui_theme_rebuild_assertions() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!(
        "lx-lxui-stage8-theme-rebuild-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/stage8_theme_rebuild/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "stage8 theme rebuild demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "theme_rebuild appearance first=true same_frame=true passes=1,2 builds=1,2",
            "theme_rebuild stable passes=1 builds=4 dark=true",
            "theme_rebuild font_size y=16->33 grew=true passes=1,2",
            "theme_rebuild anim dirty=true mid=true animating=true",
            "theme_rebuild dispatch dark=true passes=2 builds=3",
            "theme_rebuild click same_frame=true passes=2 builds=4",
            "theme_rebuild fade mid=true end=true frames=8 ok=true",
            "theme_rebuild repeat dark=true animating=false",
            "theme_rebuild settle dark=true animating=false",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stage8_ellipsis_edge_ports_cpui_wrap_edge_assertions() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!(
        "lx-lxui-stage8-ellipsis-edge-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/stage8_ellipsis_edge/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "stage8 ellipsis edge demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "ellipsis_edge rtl dir=true,false",
            "ellipsis_edge squeeze width=true,true,true offsets=true wrap=1",
            "ellipsis_edge rtl_clamp lines=1 trunc=true width=true ell_left=true text_right=true outside_white=true",
            "ellipsis_edge align start=true end=true ltr_start=true ltr_end=true",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stage8_rich_text_style_ports_cpui_run_kind_assertions() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!(
        "lx-lxui-stage8-rich-text-style-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/stage8_rich_text_style/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "stage8 rich text style demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "dsl code=true italic=true strike=true",
            "italic diff=true",
            "strike dark=true",
            "kind code=244,244,245,255 link=37,99,235,255 tag=233,233,235,255",
            "a11y links=2 plan=true alice=true",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stage8_png_perf_encodes_large_bitmap_with_roundtrip() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-stage8-png-perf-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/stage8_png_perf/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "stage8 png perf demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "big roundtrip=true size=1871",
            "quantized ok=true size=1478",
            "bit16 roundtrip=true size=4946",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stage8_icons_ports_cpui_icon_geometry_assertions() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-stage8-icons-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/stage8_icons/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "stage8 icons demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    // 阶段 8 测试移植第三批：cpui icons.rs 全部图标断言（几何、颜色、尺寸随字号、
    // hover、按钮内点击穿透、icon-only 名称与 tooltip、Minus 直线整像素对齐）。
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "icons_count=326 bad_ink=0 bad_outside=0",
            "icons_color red=true",
            "icon_size ok=true red=true",
            "icon_hover=true",
            "button_icon square=true names=true tooltip=true clicks=1",
            "line_whole x1=true x125=true",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// 阶段 8 测试移植第四批：cpui password.rs 密码显示/隐藏与 textarea 默认 3 行。
#[test]
fn stage8_password_ports_cpui_password_assertions() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-stage8-password-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/stage8_password/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "stage8 password demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "password_hidden role=30 masked=true show_button=true",
            "password_show plain=true hide_button=true",
            "password_hide masked=true show_button=true",
            "password_secret unchanged=true",
            "textarea_rows line=32 area=96 ok=true role=31 multiline=true",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// 阶段 8 测试移植第七批：cpui states.rs 状态样式与过渡动画断言。
#[test]
fn stage8_states_ports_cpui_state_style_assertions() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-stage8-states-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/stage8_states/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "stage8 states demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "state_hover base=16777215",
            "state_hover hover=1056816",
            "state_child_hover card=1056816",
            "state_press active=4214880",
            "state_release hover=1056816",
            "state_leave base=16777215",
            "state_focus_within edge=16711680",
            "state_motion midway=true in_flight=true settled=1056816",
            "state_scroll_off hover_mid=true hover_end=1056816 focus_mid=true focus_end=16711680",
            "state_feedback_off immediate=1056816 repaint=false",
            "state_feedback_on repaint=true",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stage8_zoom_ports_cpui_zoom_assertions() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-stage8-zoom-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/stage8_zoom/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "stage8 zoom demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "zoom_clamp low=0.5 high=3 nan=1",
            "zoom_window width=200 height=150",
            "zoom_click clicks=1 px=20 py=20",
            "zoom_a11y nodes=2 scale_ok=true",
            "zoom_render painted=true bg=true",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stage8_a11y_ports_cpui_access_assertions() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-stage8-a11y-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/stage8_a11y/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "stage8 a11y demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "a11y_static heading=设置 text=说明文字 input=original button=提交表单",
            "a11y_numeric slider=4 min=0 max=10",
            "a11y_alt image=公司标志",
            "a11y_actions click=1 value=张三 change=1 slider=5 values=1 focus=true",
            "a11y_action_ok click=true set=true step=true focus=true",
            "a11y_modal dialog=1 buttons=1 inputs=0 bg_click=1 bg_chars=0 bg_action=false",
            "a11y_modal_close escaped=true restored=true modal_off=true value=original",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stage8_keys_ports_cpui_keys_assertions() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-stage8-keys-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/stage8_keys/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "stage8 keys demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "keys_unfocused backspace=true enter=true text=张三",
            "keys_input backspace=false text=张 left=false escape=true",
            "keys_button clicks=1 enter=false space=false after=3 backspace=true",
            "keys_move first=false second=true text=张",
            "keys_modal escape=false closed=true after=true",
            "replay_key actions=1 raw=true received=true app=false",
            "replay_paste actions=1 raw=true received=true text=abc",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stage8_sorting_ports_cpui_sorting_assertions() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-stage8-sorting-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/stage8_sorting/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "stage8 sorting demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "sorting_cycle asc=0:asc names=a.txt,b.txt,c.txt desc=0:desc names=c.txt,b.txt,a.txt off=none names=c.txt,b.txt,a.txt changes=3",
            "sorting_other sort=1:asc names=c.txt,a.txt,b.txt",
            "sorting_headers headers=Name,Size name=none size=asc size2=desc",
            "sorting_keys enter=0:asc space=0:desc",
            "sorting_plain headers=0 labels=",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stage8_selection_ports_cpui_selection_assertions() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-stage8-selection-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/stage8_selection/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "stage8 selection demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "selection_drag copied=hello world 你好 consumed=true empty=true empty_consumed=false",
            "selection_clicks word=hello all=hello world 你好 span=0:5 all_span=0:18",
            "selection_plain copied=true consumed=false",
            "selection_input word=alpha consumed=true",
            "selection_wrap copied=AA",
            "selection_escape collapsed=true",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stage8_selection_remaining_ports_cpui_editing_assertions() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!(
        "lx-lxui-stage8-selection-remaining-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/stage8_selection_remaining/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "stage8 selection remaining demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "edit_select_all text=x",
            "edit_shift_word selected=world text=hello x",
            "edit_shift_char text=ab",
            "edit_clipboard copied=几个字 consumed=true unchanged=true cut=几个字 cut_consumed=true after=剪切这 nosel=true paste=剪切这第一行 第二行",
            "edit_multiline text=true len=9",
            "edit_password copy=true cut=true after=密abc hidden=true dbl=true",
            "edit_shift_click copied=hello world",
            "edit_rich highlight=true copied=Hello world a11y=Hello world",
            "edit_autoscroll before=0 y=12 x=13",
            "edit_a11y text=beta span=6:10",
            "edit_bridge wrote=true read=true cleared=true",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stage8_text_input_remaining_ports_cpui_editing_assertions() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!(
        "lx-lxui-stage8-text-input-remaining-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/stage8_text_input_remaining/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "stage8 text input remaining demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "input_paste_empty pasted=true changed=false text=keep",
            "input_paste_text pasted=true changed=true text=粘贴",
            "input_readonly read_only=true pasted=false changed=false text=只读的内容 copy=只读的内容 cut=0 submit=true",
            "input_max_length typed=中文ab full=中文ab rejected=true replaced=中文xy overlong=已经超过四个字 backspace=已经超过四个 paste=中文ab",
            "input_enter multiline_ro_sub=false multiline_max_sub=false multiline_max_text=ab single_ro_sub=true",
            "input_vertical up1=10 up2=8 down1=10 down2=19 shift=10:8 horiz=1 edit=2",
            "input_scroll home=0 end=136 back=0 paint=true",
            "input_autoscroll dt0=0 y1=12 y2=37",
            "input_a11y set=true text=a b c ch1=1 same=true ch2=1 multi=true ro_set=false ro_text=只读",
            "input_span_sel parent=Hello world tag link=world:0:5 tag=tag:0:3",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stage8_text_input_more_ports_ime_undo_wrap_scroll_assertions() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!(
        "lx-lxui-stage8-text-input-more-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/stage8_text_input_more/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "stage8 text input more demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "ime_preedit=true commit=true",
            "ime_blocks_undo=true undo_after_cancel=true",
            "ime_blocks_editing=true edit_after_cancel=true",
            "ime_click_clears=true",
            "undo_redo=true",
            "wrap_visual=true home=21 end=42 up=4 down=46",
            "max_rows=true h1=28.8 h2=45.6 h3=62.4 h4=62.4",
            "textarea_scroll=true wheel=40 top=0 bottom=284",
            "cmd_backspace=true",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stage8_text_metrics_ports_cpui_text_metrics_assertions() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!(
        "lx-lxui-stage8-text-metrics-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/stage8_text_metrics/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "stage8 text metrics demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "metrics ab=true single=true lh=true h2=true def=true",
            "wrap plain=1:false spaced=2:false clamped=1:true keep=0:2 width=true",
            "heights plain=true wrap=true clamp=true default=true rich=true",
            "clamp_select copied=AA span=0:2",
            "ellipsis clamped=true plain=255,255,255,255",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stage8_rich_text_ports_cpui_rich_text_assertions() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-stage8-rich-text-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/stage8_rich_text/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "stage8 rich text demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "dsl n=2 text=AA AA bold=true underline=true bg=true",
            "wrap plain=true rich=true same=true",
            "paint bg=255,255,0,255 underline=0,0,0,255 plain=255,255,255,255",
            "bold=true",
        ],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

fn run_lxui_demo(name: &str, expected: &[&str]) {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let demo = root.join(format!("packages/lxui/examples/{}/main.lx", name));
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "{} demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}",
        name
    );
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        expected,
        "{} stdout 不符合预期\nstderr:\n{stderr}",
        name
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn svg_demo_rasterizes_safe_subset() {
    run_lxui_demo(
        "svg_demo",
        &[
            "svg_rect=ok",
            "svg_circle=ok",
            "svg_path=ok",
            "svg_dims=8x8",
            "svg_gradient=ok",
            "svg_filter=ok",
            "svg_use=ok",
            "svg_text=ok",
            "svg_clip=ok",
            "svg_mask=ok",
            "svg_filter_adv=ok",
        ],
    );
}

#[test]
fn webp_demo_decodes_vp8l_fixture() {
    run_lxui_demo(
        "webp_demo",
        &[
            "true",
            "2",
            "2",
            "255",
            "0",
            "0",
            "255",
            "0",
            "255",
            "255",
            "255",
            "550",
            "368",
            "2",
            "anim_frames=2",
            "anim_frame1_riff=38",
            "2",
            "2",
            "255",
            "0",
            "0",
            "255",
            "anim_first=ok",
        ],
    );
}

#[test]
fn pdf_demo_rasterizes_vector_page() {
    run_lxui_demo(
        "pdf_demo",
        &[
            "pdf_fill=ok",
            "pdf_stroke=ok",
            "pdf_image=ok",
            "pdf_clip=ok",
            "pdf_form=ok",
            "pdf_shading=ok",
            "pdf_type3=ok",
            "pdf_softmask=ok",
            "pdf_truetype=ok",
            "pdf_softmask_alpha=ok",
            "pdf_truetype_composite=ok",
            "pdf_type0_cid=ok",
            "pdf_softmask_nested=ok",
            "pdf_softmask_bc=ok",
            "pdf_softmask_tr=ok",
            "pdf_type0_cid_map=ok",
            "pdf_softmask_tr_n2=ok",
            "pdf_cff=ok",
            "pdf_cff_otto=ok",
            "pdf_cidfonttype0_cff=ok",
            "pdf_cff_curves=ok",
            "pdf_softmask_tr_n05=ok",
            "pdf_softmask_image=ok",
            "pdf_cff_hintmask=ok",
            "pdf_cff_fixed=ok",
        ],
    );
}

#[test]
fn office_demo_rasterizes_ooxml_layouts() {
    run_lxui_demo(
        "office_demo",
        &[
            "office_docx=ok",
            "office_pptx=ok",
            "office_xlsx=ok",
            "office_embed=ok",
            "office_odt=ok",
            "office_ods=ok",
            "office_odp=ok",
            "office_docx_pages=ok",
            "office_pptx_pages=ok",
            "office_xlsx_pages=ok",
            "office_odt_pages=ok",
            "office_ods_pages=ok",
            "office_odp_pages=ok",
            "office_glyph_cache=ok",
        ],
    );
}

#[test]
fn stage8_rich_text_more_ports_weight_padding_and_states() {
    run_lxui_demo(
        "stage8_rich_text_more",
        &[
            "bold_ink=true rows_differ=true",
            "weight_cache=true weight_ink=true",
            "code_pad=true tag_pad=true",
            "link_states=true tag_states=true",
        ],
    );
}

#[test]
fn stage8_rich_text_span_ports_per_span_link_interaction() {
    run_lxui_demo(
        "stage8_rich_text_span",
        &[
            "span_hover_iso=true diff=true",
            "span_focus_iso=true diff=true",
            "hover_hit=true hover_state=true",
            "click_span=true focus=true",
            "middle_span=true",
            "keyboard_span=true",
            "a11y_span=true",
        ],
    );
}

#[test]
fn stage8_rich_text_gaps_ports_italic_cursor_fade_and_disabled_links() {
    run_lxui_demo(
        "stage8_rich_text_gaps",
        &[
            "italic_face rows=true render=true cache=true",
            "cursor link=true text=true off=true disabled=true",
            "hover_fade mid=true end=true repaint=true diff=true",
            "disabled_links tab=true click=true enter=true a11y=true",
            "non_ascii_italic face=true italic=true bold=true",
            "disabled_controls hover=true click=true wheel=true input=true tab=true a11y=true dim=true",
            "disabled_parent click=true tab=true a11y=true dim=true",
        ],
    );
}

#[test]
fn stage8_ellipsis_more_ports_ink_kerning_and_rtl_mirror() {
    run_lxui_demo(
        "stage8_ellipsis_more",
        &[
            "ink_squeeze neg=true tight=true",
            "narrow_ell trunc=true fit=true drawn=true",
            "kern av=true narrower=true",
            "rtl_mirror map=true flip=true dir=true drawn=true",
            "offsets squeeze=true rtl_order=true",
            "ellipsis_dots wide=true narrow=true tiny=true",
            "punct_ink right=true left=true mid=true squeezed=true",
        ],
    );
}

#[test]
fn stage8_rounded_clip_ports_cpui_rounded_clip_assertions() {
    run_lxui_demo(
        "stage8_rounded_clip",
        &["rounded_clip_center=ok", "rounded_clip_corner=ok"],
    );
}

#[test]
fn stage8_form_ports_cpui_form_required_and_error_assertions() {
    run_lxui_demo("stage8_form", &["form_required=ok", "form_error=ok"]);
}

#[test]
fn stage8_font_inheritance_ports_cpui_font_inheritance_assertions() {
    run_lxui_demo("stage8_font_inheritance", &["font_inheritance=ok"]);
}

#[test]
fn stage8_pointer_dnd_ports_cpui_pointer_dnd_assertions() {
    run_lxui_demo("stage8_pointer_dnd", &["pointer_dnd=ok"]);
}

#[test]
fn stage8_transform_ports_cpui_transform_paint_assertions() {
    run_lxui_demo("stage8_transform", &["transform=ok"]);
}

#[test]
fn stage8_scroll_smooth_ports_cpui_scroll_smooth_assertions() {
    run_lxui_demo("stage8_scroll_smooth", &["scroll_smooth=ok"]);
}

#[test]
fn stage8_submenu_ports_cpui_submenu_assertions() {
    run_lxui_demo("stage8_submenu", &["submenu=ok"]);
}

#[test]
fn stage8_popups_ports_cpui_popups_core_assertions() {
    run_lxui_demo("stage8_popups", &["popups=ok"]);
}

#[test]
fn stage8_combobox_ports_cpui_combobox_core_assertions() {
    run_lxui_demo("stage8_combobox", &["combobox=ok"]);
}

#[test]
fn stage8_calendar_ports_cpui_calendar_core_assertions() {
    run_lxui_demo("stage8_calendar", &["calendar=ok"]);
}

#[test]
fn stage8_tree_ports_cpui_tree_core_assertions() {
    run_lxui_demo("stage8_tree", &["tree=ok"]);
}

#[test]
fn stage8_ime_ports_cpui_ime_core_assertions() {
    run_lxui_demo("stage8_ime", &["ime=ok"]);
}

#[test]
fn stage8_control_route_wires_states_into_dispatch_and_paint() {
    run_lxui_demo("stage8_control_route", &["control_route=ok"]);
}

#[test]
fn stage8_menu_bar_ports_cpui_menu_bar_assertions() {
    run_lxui_demo("stage8_menu_bar", &["menu_bar=ok"]);
}

#[test]
fn stage8_tree_virtual_ports_cpui_tree_virtualization_assertions() {
    run_lxui_demo("stage8_tree_virtual", &["tree_virtual=ok"]);
}

#[test]
fn stage8_font_metrics_ports_platform_metric_hooks_and_fallbacks() {
    run_lxui_demo("stage8_font_metrics", &["font_metrics=ok"]);
}

#[test]
fn stage8_pagination_ports_cpui_pagination_core_assertions() {
    run_lxui_demo("stage8_pagination", &["pagination=ok"]);
}

#[test]
fn stage8_accordion_ports_cpui_accordion_core_assertions() {
    run_lxui_demo("stage8_accordion", &["accordion=ok"]);
}

#[test]
fn stage8_choice_group_ports_cpui_radio_and_toggle_assertions() {
    run_lxui_demo("stage8_choice_group", &["choice_group=ok"]);
}

#[test]
fn stage8_resizable_ports_cpui_resizable_core_assertions() {
    run_lxui_demo("stage8_resizable", &["resizable=ok"]);
}

#[test]
fn stage8_steps_ports_cpui_steps_assertions() {
    run_lxui_demo("stage8_steps", &["steps=ok"]);
}

#[test]
fn stage8_breadcrumb_ports_cpui_breadcrumb_assertions() {
    run_lxui_demo("stage8_breadcrumb", &["breadcrumb=ok"]);
}

#[test]
fn stage8_skeleton_ports_cpui_skeleton_assertions() {
    run_lxui_demo("stage8_skeleton", &["skeleton=ok"]);
}

#[test]
fn stage8_drawer_ports_cpui_drawer_assertions() {
    run_lxui_demo("stage8_drawer", &["drawer=ok"]);
}

#[test]
fn stage8_file_dialog_ports_cpui_file_dialog_assertions() {
    run_lxui_demo("stage8_file_dialog", &["file_dialog=ok"]);
}

#[test]
fn stage8_floating_panel_ports_cpui_floating_panel_assertions() {
    run_lxui_demo("stage8_floating_panel", &["floating_panel=ok"]);
}

#[test]
fn stage8_avatar_ports_cpui_avatar_assertions() {
    run_lxui_demo("stage8_avatar", &["avatar=ok"]);
}

#[test]
fn stage8_description_list_ports_cpui_description_list_assertions() {
    run_lxui_demo("stage8_description_list", &["description_list=ok"]);
}

#[test]
fn stage8_sheet_ports_cpui_sheet_assertions() {
    run_lxui_demo("stage8_sheet", &["sheet=ok"]);
}

#[test]
fn stage8_dropdown_menu_ports_cpui_dropdown_menu_assertions() {
    run_lxui_demo("stage8_dropdown_menu", &["dropdown_menu=ok"]);
}

#[test]
fn stage8_select_ports_cpui_select_assertions() {
    run_lxui_demo("stage8_select", &["select=ok"]);
}

#[test]
fn stage8_stick_to_end_ports_cpui_stick_to_end_assertions() {
    run_lxui_demo("stage8_stick_to_end", &["stick_to_end=ok"]);
}

#[test]
fn stage8_modal_focus_ports_cpui_modal_focus_assertions() {
    run_lxui_demo("stage8_modal_focus", &["modal_focus=ok"]);
}

#[test]
fn stage8_number_input_ports_cpui_number_assertions() {
    run_lxui_demo("stage8_number_input", &["number_input=ok"]);
}

#[test]
fn stage8_color_picker_ports_cpui_color_picker_assertions() {
    run_lxui_demo("stage8_color_picker", &["color_picker=ok"]);
}

#[test]
fn stage8_table_selection_ports_cpui_table_selection_assertions() {
    run_lxui_demo("stage8_table_selection", &["table_selection=ok"]);
}

#[test]
fn stage8_focus_return_ports_cpui_focus_return_assertions() {
    run_lxui_demo("stage8_focus_return", &["focus_return=ok"]);
}

#[test]
fn stage8_scrollbars_ports_cpui_scrollbars_assertions() {
    run_lxui_demo("stage8_scrollbars", &["scrollbars=ok"]);
}

#[test]
fn scrollbar_interaction_demo_covers_builtin_dispatch_interactions() {
    run_lxui_demo("scrollbar_interaction", &["scrollbar_interaction=ok"]);
}

#[test]
fn stage8_caret_ports_cpui_caret_assertions() {
    run_lxui_demo("stage8_caret", &["caret=ok"]);
}

#[test]
fn stage8_local_state_ports_cpui_local_assertions() {
    run_lxui_demo("stage8_local_state", &["local_state=ok"]);
}

#[test]
fn stage8_requests_ports_cpui_requests_assertions() {
    run_lxui_demo("stage8_requests", &["requests=ok"]);
}

#[test]
fn stage8_nesting_ports_cpui_nesting_assertions() {
    run_lxui_demo("stage8_nesting", &["nesting=ok"]);
}

#[test]
fn stage8_values_ports_cpui_values_assertions() {
    run_lxui_demo("stage8_values", &["values=ok"]);
}

#[test]
fn stage8_design_ports_cpui_design_assertions() {
    run_lxui_demo("stage8_design", &["design=ok"]);
}

#[test]
fn stage8_locale_ports_cpui_locale_assertions() {
    run_lxui_demo("stage8_locale", &["locale=ok"]);
}

#[test]
fn stage8_variants_ports_cpui_variants_assertions() {
    run_lxui_demo("stage8_variants", &["variants=ok"]);
}

#[test]
fn stage8_actions_ports_cpui_actions_assertions() {
    run_lxui_demo("stage8_actions", &["actions=ok"]);
}

#[test]
fn stage8_custom_widgets_ports_cpui_custom_widgets_assertions() {
    run_lxui_demo("stage8_custom_widgets", &["custom_widgets=ok"]);
}

#[test]
fn stage8_controls_ports_cpui_controls_assertions() {
    run_lxui_demo("stage8_controls", &["controls=ok"]);
}

#[test]
fn stage8_widgets_ports_cpui_widgets_assertions() {
    run_lxui_demo("stage8_widgets", &["widgets=ok"]);
}

#[test]
fn stage8_frame_flow_ports_cpui_frame_assertions() {
    run_lxui_demo("stage8_frame_flow", &["frame_flow=ok"]);
}

#[test]
fn stage8_window_flow_ports_cpui_windows_assertions() {
    run_lxui_demo("stage8_window_flow", &["window_flow=ok"]);
}

#[test]
fn stage8_interaction_ports_cpui_interaction_assertions() {
    run_lxui_demo("stage8_interaction", &["interaction=ok"]);
}

#[test]
fn stage8_api_ports_cpui_api_assertions() {
    run_lxui_demo("stage8_api", &["api=ok"]);
}

#[test]
fn stage8_partial_parallel_ports_cpui_partial_and_parallel_assertions() {
    run_lxui_demo("stage8_partial_parallel", &["partial_parallel=ok"]);
}

#[test]
fn quit_demo_covers_default_intercept_and_on_quit() {
    run_lxui_demo(
        "quit_demo",
        &[
            "shortcut=true,true,true,false,false,false,false",
            "default=true,requests=1,allowed=true,on_quit=1",
            "deny=false,pending=false,cancels=1",
            "allow=true,allowed_state=true,on_quit=2",
            "intercept=false,pending=true,confirmed=true,pending_after=false,on_quit=3",
            "cancel=false,allowed=false,cancels=1",
            "quit_demo=ok",
        ],
    );
}

#[test]
fn stage8_render_baseline_converts_pixels_and_diffs_bitmaps() {
    run_lxui_demo("stage8_render_baseline", &["render_baseline=ok"]);
}

#[test]
fn stage8_window_e2e_cached_frames_draw_and_skip() {
    run_lxui_demo("stage8_window_e2e", &["window_e2e=ok"]);
}

#[test]
fn stage8_window_chrome_layout_and_applier() {
    run_lxui_demo("stage8_window_chrome", &["window_chrome=ok"]);
}

#[test]
fn hud_demo_covers_fps_embed_and_overlay() {
    run_lxui_demo("hud_demo", &["hud_demo=ok"]);
}

#[test]
fn transition_demo_covers_dsl_implicit_animation() {
    run_lxui_demo("transition_demo", &["transition_demo=ok"]);
}

#[test]
fn segmented_slider_demo_covers_slide_animation_and_hit_geometry() {
    run_lxui_demo("segmented_slider_demo", &["segmented_slider_demo=ok"]);
}

#[test]
fn icon_text_demo_covers_dsl_and_optical_alignment() {
    run_lxui_demo("icon_text_demo", &["icon_text_demo=ok"]);
}

#[test]
fn async_job_demo_covers_nonblocking_standard() {
    run_lxui_demo("async_job_demo", &["async_job_demo=ok"]);
}

#[test]
fn task_demo_covers_ui_callback_standard() {
    run_lxui_demo("task_demo", &["task_demo=ok"]);
}

#[test]
fn form_control_demo_covers_configurable_input_and_select() {
    run_lxui_demo("form_control_demo", &["form_control_demo=ok"]);
}

#[test]
fn button_states_demo_covers_naive_ui_variants_and_states() {
    run_lxui_demo("button_states_demo", &["button_states_demo=ok"]);
}

#[test]
fn gallery_demo_lists_all_controls_and_renders_previews() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-gallery-demo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxui/examples/gallery_demo/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .arg("--")
        .arg("--verify")
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "gallery_demo verify 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout.trim_end(),
        "gallery_demo=ok|count=96|categories=7|rendered=96",
        "stderr:\n{stderr}"
    );

    let shot = dir.join("gallery.png");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .arg("--")
        .arg("--shot")
        .arg(&shot)
        .arg("dialog")
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "gallery_demo --shot 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout.trim_end(),
        format!("gallery_demo=ok|shot={}|selected=dialog", shot.display()),
        "stderr:\n{stderr}"
    );
    let bytes = std::fs::read(&shot).unwrap();
    assert!(bytes.starts_with(&[0x89, b'P', b'N', b'G']), "截图不是 PNG");
    assert!(bytes.len() > 5_000, "截图过小: {}", bytes.len());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lxpf_window_e2e_presents_lxui_frame() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxpf-window-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let demo = root.join("packages/lxpf/examples/window_e2e/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "window_e2e 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let expected_present = if cfg!(target_os = "macos") { "0" } else { "-1" };
    let expected = format!(
        "present={expected_present} traffic={expected_present} current={expected_present} null_traffic=-1 invalid=-1,-1,-1 current_after=-1 active_ok=true active_null=0 cleared=0 destroyed=0\nwindow_e2e=ok"
    );
    assert_eq!(stdout.trim_end(), expected, "stderr:\n{stderr}");
}

#[test]
fn app_runtime_window_runs_hooks_and_quits() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-window-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let lxui = root.join("packages/lxui");
    let toml = format!(
        "[package]\nname = \"win_app\"\nversion = \"0.1.0\"\n\n[deps]\nlxui = {{ path = \"{}\" }}\n",
        lxui.display()
    );
    std::fs::write(dir.join("lx.toml"), toml).unwrap();
    let main_src = r#"use lxui::app_runtime::run_app_window
use lxui::app_runtime::WindowConfig
use lxui::app_runtime::HostEvent
use lxui::app_runtime::EventOutcome
use lxui::app_runtime::TickResult
use lxui::layout::BuildCtx
use lxui::theme::ThemeRuntime
use lxui::widget::Widget
use lxui::style::Style

#[derive(Hot)]
struct WinState { ticks: i32 }

fn view(ctx: &mut BuildCtx, st: &mut WinState, rt: &mut ThemeRuntime): Widget {
    let _ = ctx
    let _ = st
    let _ = rt
    return Widget::container(Style::default().w_fill().h_fill(), Vec::new())
}

fn on_event(st: &mut WinState, ev: &HostEvent): EventOutcome {
    let _ = st
    let _ = ev
    return EventOutcome { redraw: false, quit: false }
}

fn on_tick(st: &mut WinState, now_ms: i64): TickResult {
    let _ = now_ms
    st.ticks = st.ticks + 1
    let mut quit = false
    if st.ticks >= 3 {
        quit = true
    }
    return TickResult { redraw: st.ticks == 1, quit: quit, wait_ms: 1 }
}

fn main() {
    let cfg = WindowConfig { title: "lxui smoke", width: 160, height: 100, x: None, y: None }
    run_app_window(WinState { ticks: 0 }, view, on_event, on_tick, cfg)
    println("window_loop=ok")
}
"#;
    std::fs::write(dir.join("main.lx"), main_src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(dir.join("main.lx"))
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "统一窗口运行时夹具运行失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stdout.contains("window_loop=ok"),
        "未跑到 run_app_window 返回\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn app_runtime_hot_delivers_host_events_and_ticks() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-hot-events-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let lxui = root.join("packages/lxui");
    let toml = format!(
        "[package]\nname = \"hot_events\"\nversion = \"0.1.0\"\n\n[deps]\nlxui = {{ path = \"{}\" }}\n",
        lxui.display()
    );
    std::fs::write(dir.join("lx.toml"), toml).unwrap();
    let main_src = r#"use lxui::app_runtime::run_app_window
use lxui::app_runtime::WindowConfig
use lxui::app_runtime::HostEvent
use lxui::app_runtime::EventOutcome
use lxui::app_runtime::TickResult
use lxui::color::Color
use lxui::layout::BuildCtx
use lxui::theme::ThemeRuntime
use lxui::widget::Widget
use lxui::style::Style

#[derive(Hot)]
struct EvState { probe: i32 }

fn view(ctx: &mut BuildCtx, st: &mut EvState, rt: &mut ThemeRuntime): Widget {
    let _ = ctx
    let _ = rt
    let r = (st.probe as f32) / 255.0f32
    return Widget::container(
        Style::default().w_fill().h_fill().bg(Color::rgba(r, 0.0f32, 0.0f32, 1.0f32)),
        Vec::new()
    )
}

fn on_event(st: &mut EvState, ev: &HostEvent): EventOutcome {
    if ev.kind == 3 && ev.mouse_kind == 1 && ev.mouse_button == 1 && ev.mouse_x > 11.0f32 && ev.mouse_x < 13.0f32 {
        st.probe = st.probe + 2
    }
    if ev.kind == 2 && ev.key == 65 && ev.text == "A" {
        st.probe = st.probe + 4
    }
    if ev.kind == 4 && ev.focus {
        st.probe = st.probe + 8
    }
    if ev.kind == 9 && ev.menu_action == -5 {
        st.probe = st.probe + 16
    }
    if ev.kind == 8 && ev.preedit == "ni" && ev.ime_cursor == 2 {
        st.probe = st.probe + 32
    }
    if ev.kind == 8 && ev.commit == "你" {
        st.probe = st.probe + 64
    }
    if ev.kind == 6 && ev.modifiers == 5 {
        st.probe = st.probe + 16
    }
    return EventOutcome { redraw: true, quit: false }
}

fn on_tick(st: &mut EvState, now_ms: i64): TickResult {
    let _ = now_ms
    st.probe = st.probe + 1
    return TickResult { redraw: true, quit: false, wait_ms: 16 }
}

fn main() {
    let cfg = WindowConfig { title: "hot events", width: 64, height: 48, x: None, y: None }
    run_app_window(EvState { probe: 0 }, view, on_event, on_tick, cfg)
}
"#;
    std::fs::write(dir.join("main.lx"), main_src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("build")
        .arg(dir.join("main.lx"))
        .arg("--dev-module")
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "热事件夹具构建失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let module_path = dir.join(format!("main.{}", std::env::consts::DLL_EXTENSION));
    #[cfg(unix)]
    {
        use lx_dev_host::{
            HotModule, LX_HOT_EV_FOCUS, LX_HOT_EV_IME_COMMIT, LX_HOT_EV_IME_PREEDIT, LX_HOT_EV_KEY,
            LX_HOT_EV_MENU, LX_HOT_EV_MODIFIER, LX_HOT_EV_POINTER, LX_HOT_POINTER_DOWN,
            LxHotConfig, LxHotEvent, LxHotFrameDesc,
        };
        let hot = HotModule::load(&module_path).expect("加载热模块失败");
        let cfg = LxHotConfig {
            width: 64,
            height: 48,
            scale: 1.0,
            ..LxHotConfig::default()
        };
        hot.init(&cfg, None).expect("初始化热模块失败");
        assert_eq!(hot.window_width_pref(), Some(64), "应导出窗口宽度偏好");
        assert_eq!(hot.window_height_pref(), Some(48), "应导出窗口高度偏好");
        assert_eq!(
            hot.window_title_pref().as_deref(),
            Some("hot events"),
            "应导出窗口标题偏好"
        );
        assert_eq!(hot.window_x_pref(), None);
        assert_eq!(hot.window_y_pref(), None);
        let mut rgba = vec![0u8; 64 * 48 * 4];
        let desc = LxHotFrameDesc {
            width: 64,
            height: 48,
            scale: 1.0,
            clear: 0,
            time_ms: 100,
        };
        hot.frame(&desc, &mut rgba).expect("首帧失败");
        assert!(
            (rgba[0] as i32 - 1).abs() <= 1,
            "首帧 tick 应使状态为 1，实际 r={}",
            rgba[0]
        );
        let s0 = hot.save_state().expect("首帧快照失败");

        // 右键按下：flags 高 8 位携带 lxpf 鼠标按键码（1=右键）；随后发送字键、焦点、菜单、IME 预编辑/提交。
        hot.event(&LxHotEvent {
            kind: LX_HOT_EV_POINTER,
            flags: LX_HOT_POINTER_DOWN | (1u32 << 8),
            x: 12.0,
            y: 10.0,
            ..Default::default()
        });
        let text_key = b"A";
        hot.event(&LxHotEvent {
            kind: LX_HOT_EV_KEY,
            key: 65,
            text: text_key.as_ptr(),
            text_len: text_key.len(),
            ..Default::default()
        });
        hot.event(&LxHotEvent {
            kind: LX_HOT_EV_FOCUS,
            flags: 1,
            ..Default::default()
        });
        hot.event(&LxHotEvent {
            kind: LX_HOT_EV_MENU,
            key: (-5i32) as u32,
            ..Default::default()
        });
        let preedit = "ni".as_bytes();
        hot.event(&LxHotEvent {
            kind: LX_HOT_EV_IME_PREEDIT,
            key: 2,
            text: preedit.as_ptr(),
            text_len: preedit.len(),
            ..Default::default()
        });
        let commit = "你".as_bytes();
        hot.event(&LxHotEvent {
            kind: LX_HOT_EV_IME_COMMIT,
            text: commit.as_ptr(),
            text_len: commit.len(),
            ..Default::default()
        });
        hot.event(&LxHotEvent {
            kind: LX_HOT_EV_MODIFIER,
            modifiers: 5,
            ..Default::default()
        });
        let s_events = hot.save_state().expect("事件后快照失败");
        assert_ne!(s_events, s0, "宿主事件应由 on_host_event 处理并进入状态");
        let desc2 = LxHotFrameDesc {
            time_ms: 120,
            ..desc
        };
        hot.frame(&desc2, &mut rgba).expect("事件后帧失败");
        // 1(tick) + 2(右键按下) + 4(A 键文本) + 8(焦点) + 16(菜单 -5) + 32(IME preedit) + 64(IME commit)
        // + 16(独立修饰键) + 1(本帧 tick) = 143
        assert!(
            (rgba[0] as i32 - 143).abs() <= 1,
            "热事件字段或 tick 未完整送达，期望 r≈143 实际 r={}",
            rgba[0]
        );
        let desc3 = LxHotFrameDesc {
            time_ms: 140,
            ..desc
        };
        hot.frame(&desc3, &mut rgba).expect("第二帧失败");
        assert!(
            (rgba[0] as i32 - 144).abs() <= 1,
            "热帧每轮应驱动 on_tick，期望 r≈144 实际 r={}",
            rgba[0]
        );
        hot.retire(true);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn app_runtime_hot_snapshot_preserves_transition_state() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-hot-transition-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let lxui = root.join("packages/lxui");
    let toml = format!(
        "[package]\nname = \"hot_trans\"\nversion = \"0.1.0\"\n\n[deps]\nlxui = {{ path = \"{}\" }}\n",
        lxui.display()
    );
    std::fs::write(dir.join("lx.toml"), toml).unwrap();
    let main_src = r#"use lxui::app_runtime::run_app_window
use lxui::app_runtime::WindowConfig
use lxui::app_runtime::HostEvent
use lxui::app_runtime::EventOutcome
use lxui::app_runtime::TickResult
use lxui::dsl::column
use lxui::dsl::container
use lxui::dsl::single
use lxui::dsl::transition
use lxui::layout::BuildCtx
use lxui::theme::ThemeRuntime
use lxui::widget::Widget

#[derive(Hot)]
struct S { target: f32 }

fn view(ctx: &mut BuildCtx, st: &mut S, rt: &mut ThemeRuntime): Widget {
    let _ = ctx
    let _ = rt
    let w = st.target
    return single(ui`<column w="200" h="100"><transition prop="width" duration="200ms" easing="linear"><container w="${w}" h="40"/></transition></column>`)
}

fn on_event(st: &mut S, ev: &HostEvent): EventOutcome {
    if ev.kind == 2 && ev.key == 65 {
        st.target = 80.0f32
        return EventOutcome { redraw: true, quit: false }
    }
    return EventOutcome { redraw: false, quit: false }
}

fn on_tick(st: &mut S, now: i64): TickResult {
    let _ = st
    let _ = now
    return TickResult { redraw: false, quit: false, wait_ms: 16 }
}

fn main() {
    let cfg = WindowConfig { title: "hot trans", width: 64, height: 48, x: None, y: None }
    run_app_window(S { target: 10.0f32 }, view, on_event, on_tick, cfg)
}
"#;
    std::fs::write(dir.join("main.lx"), main_src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("build")
        .arg(dir.join("main.lx"))
        .arg("--dev-module")
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "过渡热模块夹具构建失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let module_path = dir.join(format!("main.{}", std::env::consts::DLL_EXTENSION));
    #[cfg(unix)]
    {
        use lx_dev_host::{HotModule, LX_HOT_EV_KEY, LxHotConfig, LxHotEvent, LxHotFrameDesc};
        let hot = HotModule::load(&module_path).expect("加载热模块失败");
        let cfg = LxHotConfig {
            width: 64,
            height: 48,
            scale: 1.0,
            ..LxHotConfig::default()
        };
        hot.init(&cfg, None).expect("初始化热模块失败");
        let mut rgba = vec![0u8; 64 * 48 * 4];
        let d0 = LxHotFrameDesc {
            width: 64,
            height: 48,
            scale: 1.0,
            clear: 0,
            time_ms: 100,
        };
        hot.frame(&d0, &mut rgba).expect("首帧失败");
        let text_key = b"A";
        hot.event(&LxHotEvent {
            kind: LX_HOT_EV_KEY,
            key: 65,
            text: text_key.as_ptr(),
            text_len: text_key.len(),
            ..Default::default()
        });
        hot.frame(&LxHotFrameDesc { time_ms: 200, ..d0 }, &mut rgba)
            .expect("变更帧失败");
        hot.frame(&LxHotFrameDesc { time_ms: 250, ..d0 }, &mut rgba)
            .expect("过渡中帧失败");
        let saved = hot.save_state().expect("过渡中快照失败");

        // 新模块从过渡中快照恢复：TransitionState（进行中轨道/样式/进度）必须随根快照保留。
        let hot2 = HotModule::load(&module_path).expect("加载第二热模块失败");
        hot2.init(&cfg, Some(&saved[..]))
            .expect("从过渡快照恢复失败");
        let restored = hot2.save_state().expect("恢复后快照失败");
        assert_eq!(saved, restored, "过渡状态应随 lxui 根快照完整恢复");
        hot2.frame(&LxHotFrameDesc { time_ms: 300, ..d0 }, &mut rgba)
            .expect("恢复后推进帧失败");
        let advanced = hot2.save_state().expect("推进后快照失败");
        assert_ne!(saved, advanced, "恢复后的过渡轨道应继续推进进度");
        hot.retire(true);
        hot2.retire(true);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn app_runtime_builds_hot_dev_module_without_app_code() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-hot-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let lxui = root.join("packages/lxui");
    let toml = format!(
        "[package]\nname = \"hot_app\"\nversion = \"0.1.0\"\n\n[deps]\nlxui = {{ path = \"{}\" }}\n",
        lxui.display()
    );
    std::fs::write(dir.join("lx.toml"), toml).unwrap();
    let main_src = r#"use lxui::app_runtime::run_app
use lxui::app_runtime::set_hud_enabled
use lxui::layout::BuildCtx
use lxui::theme::ThemeRuntime
use lxui::widget::Widget
use lxui::style::Style

#[derive(Hot)]
struct DemoState { count: i32, name: str, theme_seen: f32 }

fn view(ctx: &mut BuildCtx, st: &mut DemoState, rt: &mut ThemeRuntime): Widget {
    st.count = st.count + 1
    st.theme_seen = rt.system_scale
    rt.system_scale = rt.system_scale + 1.0f32
    let _ = ctx
    return Widget::container(Style::default().w_fill().h_fill(), Vec::new())
}

fn main() {
    run_app(DemoState { count: 42, name: "linc", theme_seen: 0.0f32 }, view)
    set_hud_enabled(true)
}
"#;
    std::fs::write(dir.join("main.lx"), main_src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("build")
        .arg(dir.join("main.lx"))
        .arg("--dev-module")
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "热模块构建失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let ext = std::env::consts::DLL_EXTENSION;
    let module_path = dir.join(format!("main.{ext}"));
    assert!(
        module_path.exists(),
        "缺少热模块 {}，stdout:\n{stdout}",
        module_path.display()
    );

    #[cfg(unix)]
    {
        use lx_dev_host::{HotModule, LxHotConfig, LxHotFrameDesc};
        let hot = HotModule::load(&module_path).expect("加载 lxui 热模块失败");
        let cfg = LxHotConfig {
            width: 64,
            height: 48,
            scale: 1.0,
            ..LxHotConfig::default()
        };
        hot.init(&cfg, None).expect("初始化 lxui 热运行时失败");
        let mut rgba = vec![0u8; 64 * 48 * 4];
        let desc = LxHotFrameDesc {
            width: 64,
            height: 48,
            scale: 1.0,
            clear: 0,
            time_ms: 0,
        };
        let s0 = hot.save_state().expect("首次快照失败");
        hot.frame(&desc, &mut rgba).expect("首帧失败");
        let first_pixel = [rgba[0], rgba[1], rgba[2], rgba[3]];
        assert!(
            rgba.chunks_exact(4).any(|px| px != first_pixel),
            "开启 HUD 后帧中应出现右上角浮层像素"
        );
        let s1 = hot.save_state().expect("首帧后快照失败");
        assert_ne!(s0, s1, "应用与主题状态应随帧变化进入快照");
        let mut last = s1.clone();
        let mut t = 20u64;
        while t <= 540u64 {
            let d2 = LxHotFrameDesc { time_ms: t, ..desc };
            hot.frame(&d2, &mut rgba).expect("计时帧失败");
            t = t + 20u64;
        }
        let s2 = hot.save_state().expect("计时帧后快照失败");
        assert_ne!(last, s2, "HUD 帧时间与 FPS 统计应随帧变化进入快照");
        last = s2.clone();
        hot.frame(&desc, &mut rgba).expect("末帧失败");
        assert_ne!(
            last,
            hot.save_state().expect("末帧后快照失败"),
            "帧推进应持续进入快照"
        );
        hot.restore_state(&s0).expect("恢复根快照失败");
        let s3 = hot.save_state().expect("恢复后快照失败");
        assert_eq!(s3, s0, "应用根状态 + 主题/尺寸/输入框架状态应完整恢复");
        let ev = lx_dev_host::LxHotEvent {
            kind: lx_dev_host::LX_HOT_EV_POINTER,
            flags: lx_dev_host::LX_HOT_POINTER_DOWN,
            x: 12.0,
            y: 10.0,
            ..Default::default()
        };
        hot.event(&ev);
        hot.frame(&desc, &mut rgba).expect("指针事件帧失败");
        let s_ev = hot.save_state().expect("事件后快照失败");
        assert_ne!(s_ev, s0, "输入稳定状态应随事件进入快照");
        hot.restore_state(&s0).expect("恢复事件前快照失败");
        assert_eq!(
            hot.save_state().expect("恢复事件前快照后保存失败"),
            s0,
            "输入框架状态应随根快照完整恢复"
        );
        let bad = [1u8, 2, 3, 4];
        let err = hot.restore_state(&bad).expect_err("坏快照应拒绝");
        assert!(matches!(
            err,
            lx_dev_host::HotHostError::Module { code: 3, .. }
        ));
        let s4 = hot.save_state().expect("坏快照后快照失败");
        assert_eq!(s4, s0, "坏快照失败后应保留旧状态");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn code_editor_metrics_demo_covers_metrics_and_selection_geometry() {
    let root = repo_root();
    let demo = root.join("packages/lxui/examples/code_editor_metrics_demo/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "code_editor_metrics_demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec!["code_editor_metrics=ok|col=0,1,1,3|utf8=0,1,4,5,5|corners=4,4,4,0"],
        "stdout 不符合预期\nstderr:\n{stderr}"
    );
}

#[test]
fn code_editor_demo_covers_selection_hit_ime_and_scale() {
    let root = repo_root();
    let demo = root.join("packages/lxui/examples/code_editor_demo/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "code_editor_demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stdout
            .lines()
            .any(|l| l.starts_with("code_editor_demo=ok|rows=5|scales=4|ime_diff=")),
        "stdout 不符合预期\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
}

#[test]
fn code_editor_interaction_demo_covers_stateful_editing_and_dsl() {
    let root = repo_root();
    let demo = root.join("packages/lxui/examples/code_editor_interaction_demo/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "code_editor_interaction_demo 失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stdout
            .lines()
            .any(|l| l.starts_with("code_editor_interaction_demo=ok|lines=")),
        "stdout 不符合预期\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
}
