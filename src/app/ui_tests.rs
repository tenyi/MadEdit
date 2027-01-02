//! 以 egui_kittest 模擬鍵盤與輸入法事件的整合測試（不開視窗、不需 GPU）

use eframe::egui::{self, Event, ImeEvent, Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

use super::commands::C;
use super::dialogs::Dialog;
use super::favorites::FavTarget;
use super::{App, Confirm};
use crate::core::favorites::{FavoriteGroup, FavoriteItem};

/// 與版面無關的預設開啟面板（預覽／文件視圖／運行輸出）在測試一律先關閉：
/// 大多數測試只要編輯區本身，需要面板的測試各自顯式開啟。
fn quiet_settings() -> crate::core::settings::Settings {
    crate::core::settings::Settings {
        auto_preview: false,
        show_file_view: false,
        show_script_output: false,
        // Tests look up widgets by their Traditional Chinese labels, so the UI language must
        // not follow the test machine's locale
        ui_language: crate::core::settings::UiLanguage::ZhTw,
        ..Default::default()
    }
}

fn harness() -> Harness<'static, App> {
    // 強制 1.0 縮放：kittest 的真實視窗可能落在不同縮放比例的顯示器上，
    // 版面斷言（座標、可視範圍）必須與顯示器 DPI 無關，和視覺迴歸測試一致。
    let quiet = quiet_settings();
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_pixels_per_point(1.0)
        .with_size([1000.0, 700.0])
        .build_eframe(move |cc| App::with_settings(cc, Vec::new(), None, quiet, None));
    // 測試機的系統語言不一定是繁體中文，按鈕文字固定用原文
    h.state_mut().settings.ui_language = crate::core::settings::UiLanguage::ZhTw;
    h.run_steps(3);
    h
}

fn type_text(h: &mut Harness<'static, App>, s: &str) {
    h.event(Event::Text(s.to_string()));
    h.run_steps(2);
}

#[test]
fn tmp_diag_find_field_overflow() {
    use egui::accesskit::Role;
    let mut h = harness();
    h.state_mut().pending.push(C::Find);
    h.run_steps(3);
    h.state_mut().find.query = "dxf\n\n\n\n\n\n\n".into();
    h.run_steps(3);
    for (i, n) in h
        .query_all_by(|n| n.role() == Role::MultilineTextInput)
        .enumerate()
    {
        let r = n.rect();
        println!(
            "multiline{i}: y=[{:.0},{:.0}] h={:.0}",
            r.top(),
            r.bottom(),
            r.height()
        );
    }
    let st = h.query_by_label("無結果");
    if let Some(n) = st {
        let r = n.rect();
        println!("無結果: y=[{:.0},{:.0}]", r.top(), r.bottom());
    }
    for label in ["上一個", "下一個"] {
        let n = h
            .query_all_by(|n| n.role() == Role::Button && n.label().as_deref() == Some(label))
            .next();
        if let Some(n) = n {
            let r = n.rect();
            println!("{label}: y=[{:.0},{:.0}]", r.top(), r.bottom());
        }
    }
}

#[test]
#[ignore]
fn tmp_diag_find_field_shot() {
    let mut h = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size([460.0, 420.0])
        .wgpu()
        .build_eframe(|cc| App::with_settings(cc, Vec::new(), None, quiet_settings(), None));
    h.state_mut().pending.push(C::Find);
    h.run_steps(3);
    h.state_mut().find.query = "dxf\n\n\n\n\n\n\n".into();
    h.run_steps(3);
    // 聚焦輸入框（模擬使用者正在輸入的白色邊框狀態）
    h.state_mut().find.focus = true;
    h.run_steps(5);
    let img = h.render().expect("繪製失敗");
    img.save("target/find-multiline.png").expect("無法儲存截圖");
}

#[test]
#[ignore]
fn tmp_diag_find_field_shot_ppp150() {
    let mut h = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_pixels_per_point(1.5)
        .with_size([690.0, 630.0])
        .wgpu()
        .build_eframe(|cc| App::with_settings(cc, Vec::new(), None, quiet_settings(), None));
    h.state_mut().pending.push(C::Find);
    h.run_steps(3);
    h.state_mut().find.query = "dxf\n\n\n\n\n\n\n".into();
    h.state_mut().find.focus = true;
    h.run_steps(5);
    let img = h.render().expect("繪製失敗");
    img.save("target/find-multiline-150.png")
        .expect("無法儲存截圖");
}

fn text(h: &mut Harness<'static, App>) -> String {
    h.state_mut().doc().editor.lines.join("\n")
}

/// 標題欄快速查找框的歷史下拉：chevron 用 interact 疊在框內右端，不得推進 RTL 布局的
/// 游標（曾讓縮放按鈕疊進搜尋框），彈層也在標題欄下方而不蓋住同行控件。
#[test]
fn test_quick_search_dropdown_does_not_overlap_the_title_bar() {
    let mut h = harness();
    h.state_mut().settings.recent_finds = vec!["alpha".into(), "beta".into()];
    h.run_steps(2);
    let field = |h: &Harness<'static, App>| {
        h.query_all_by(|n| n.role() == egui::accesskit::Role::TextInput)
            .next()
            .map(|n| n.rect())
            .unwrap()
    };
    let button = |h: &mut Harness<'static, App>, label: &str| {
        h.query_all_by(|n| {
            n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some(label)
        })
        .next()
        .map(|n| n.rect())
    };
    let field_rect = field(&h);
    let zoom = button(&mut h, "縮小字型").unwrap();
    assert!(
        !field_rect.intersects(zoom),
        "搜尋框與縮小按鈕重疊：{field_rect:?} vs {zoom:?}"
    );
    // 展開彈層：選單項在標題欄下方，且仍不與標題欄上的按鈕重疊
    h.get_by(|n| {
        n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("尋找歷史")
    })
    .click();
    h.run_steps(3);
    let item = button(&mut h, "alpha").unwrap();
    assert!(
        item.top() >= zoom.bottom(),
        "彈層蓋住標題欄按鈕：{item:?} vs {zoom:?}"
    );
    assert!(
        !item.intersects(field_rect),
        "彈層蓋住搜尋框：{item:?} vs {field_rect:?}"
    );
}

/// The quick find box shows a multi-line query on one line with `\n` and must not write that
/// display text back: typing there once turned every line break into a literal backslash-n.
#[test]
fn test_quick_search_box_keeps_a_multiline_query_intact() {
    let mut h = harness();
    h.state_mut().find.query = "foo\nbar".into();
    h.run_steps(2);
    let quick = |h: &Harness<'static, App>| {
        h.query_all_by(|n| n.role() == egui::accesskit::Role::TextInput)
            .next()
            .unwrap()
            .focus()
    };
    let typing = |h: &Harness<'static, App>| {
        h.query_all_by(|n| n.role() == egui::accesskit::Role::TextInput)
            .next()
            .unwrap()
            .type_text("x")
    };
    quick(&h);
    h.run_steps(1);
    typing(&h);
    h.run_steps(2);
    assert_eq!(h.state_mut().find.query, "foo\nbar");
    // A single-line query is still edited in place.
    h.state_mut().find.query = "foo".into();
    h.run_steps(2);
    typing(&h);
    h.run_steps(2);
    assert_eq!(h.state_mut().find.query, "foox");
}

#[test]
fn test_instance_request_restores_window_without_running_ui() {
    let dir = std::env::temp_dir().join(format!("madedit-hidden-instance-{}", std::process::id()));
    let instance = crate::single_instance::Instance::start(&dir, vec![])
        .unwrap()
        .unwrap();
    let file = dir.join("external.txt");
    std::fs::write(&file, "external document").unwrap();
    let mut h = harness();
    h.state_mut().instance = Some(instance);
    assert!(
        crate::single_instance::Instance::start(&dir, vec![file])
            .unwrap()
            .is_none()
    );
    let ctx = eframe::egui::Context::default();
    let mut frame = eframe::Frame::_new_kittest();
    // 模擬最小化時只有邏輯回呼的情況，不能依賴 ui 才取出要求。
    let output = ctx.run_logic(&Default::default(), |ctx| {
        eframe::App::logic(h.state_mut(), ctx, &mut frame);
    });
    assert_eq!(text(&mut h), "external document");
    let commands: Vec<_> = output.viewport_commands.values().flatten().collect();
    assert!(
        commands
            .iter()
            .any(|cmd| matches!(cmd, eframe::egui::ViewportCommand::Minimized(false)))
    );
    assert!(
        commands
            .iter()
            .any(|cmd| matches!(cmd, eframe::egui::ViewportCommand::Focus))
    );
    drop(h.state_mut().instance.take());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn test_external_open_reuses_tabs_and_preserves_unsaved_text() {
    let dir = std::env::temp_dir().join(format!("madedit-external-open-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let first = dir.join("中文 空白.txt");
    let second = dir.join("second.txt");
    std::fs::write(&first, "first").unwrap();
    std::fs::write(&second, "second").unwrap();
    let mut h = harness();
    type_text(&mut h, "尚未儲存");
    let unsaved_id = h.state().doc().id;
    let ctx = eframe::egui::Context::default();
    h.state_mut()
        .open_external_files(&ctx, vec![first.clone(), second.clone()]);
    assert_eq!(h.state().tabs.len(), 3);
    assert_eq!(
        h.state().doc().path.as_ref(),
        Some(&second.canonicalize().unwrap())
    );
    h.state_mut()
        .open_external_files(&ctx, vec![first.clone(), first]);
    assert_eq!(h.state().tabs.len(), 3);
    assert_eq!(text(&mut h), "first");
    h.state_mut().open_external_files(&ctx, vec![]);
    assert_eq!(h.state().tabs.len(), 3);
    let unsaved = h
        .state()
        .tabs
        .iter()
        .find(|t| t.doc.id == unsaved_id)
        .unwrap();
    assert_eq!(unsaved.doc.editor.lines.join("\n"), "尚未儲存");
    assert!(unsaved.doc.is_modified());
    std::fs::remove_dir_all(dir).unwrap();
}

/// 以指定文件量測開檔到並排預覽排版完成，以及輸入文字後的更新；不含原生視窗與 GPU 呈現。
/// 執行：MADEDIT_MD_BENCH_FILE=文件 cargo test --release benchmark_markdown_preview_ui -- --ignored --nocapture
#[test]
#[ignore]
fn benchmark_markdown_preview_ui() {
    use super::mdpreview::Placement;
    use std::time::Instant;
    let path = std::path::PathBuf::from(
        std::env::var_os("MADEDIT_MD_BENCH_FILE").expect("請設定 MADEDIT_MD_BENCH_FILE"),
    );
    let mut first = Vec::new();
    let mut edit = Vec::new();
    for sample in 0..12 {
        let start = Instant::now();
        let mut h = Harness::builder()
            .allow_missing_glyphs()
            .with_size([1400.0, 900.0])
            .build_eframe(|cc| {
                let mut app = App::new(cc, vec![path.clone()], None);
                app.run(&cc.egui_ctx, C::PreviewMarkdown);
                app.tab_mut()
                    .md_preview
                    .as_mut()
                    .unwrap()
                    .set_placement(Placement::Right);
                // Opening preview activates its tab; typing measurements require the source editor.
                app.activate_view(app.active, false);
                app
            });
        h.run_steps(5);
        let elapsed = start.elapsed();
        let pv = h.state_mut().tab_mut().md_preview.as_ref().unwrap();
        assert!(!pv.anchors.is_empty());
        assert!(
            (pv.rect.width() - 700.0).abs() < 20.0,
            "指定文件也須維持左右各半，預覽寬度 {}",
            pv.rect.width()
        );
        if sample >= 3 {
            first.push(elapsed);
        }
        let version = h.state_mut().doc().version;
        h.event(Event::Text("測試內文".into()));
        let start = Instant::now();
        h.run_steps(3);
        let elapsed = start.elapsed();
        assert!(
            h.state_mut().doc().version > version,
            "量測的輸入事件必須實際修改文件"
        );
        if sample >= 3 {
            edit.push(elapsed);
        }
        // 選用的離屏截圖在計時完成後才執行，不將 GPU 初始化算入效能樣本。
        if sample == 11
            && let Some(out) = std::env::var_os("MADEDIT_MD_BENCH_SHOT")
        {
            if let Ok(line) = std::env::var("MADEDIT_MD_BENCH_TOP_LINE")
                .unwrap_or_default()
                .parse::<usize>()
            {
                h.state_mut().tab_mut().view.top_row = line;
            }
            h.run_steps(5);
            h.render().expect("預覽截圖失敗").save(out).unwrap();
        }
    }
    crate::test_support::report_benchmark("markdown_ui.open", first);
    crate::test_support::report_benchmark("markdown_ui.edit", edit);
}

/// 以含超長單行的文件量測開檔、輸入、移動游標、選取與捲動的畫面更新耗時；不含原生視窗與 GPU 呈現。
/// 執行：MADEDIT_LONGLINE_BENCH_FILE=文件 cargo test --release benchmark_long_line_ -- --ignored --nocapture
#[test]
#[ignore]
fn benchmark_long_line_editing() {
    use std::time::Instant;

    use crate::core::settings::WrapMode;

    let path = std::path::PathBuf::from(
        std::env::var_os("MADEDIT_LONGLINE_BENCH_FILE")
            .expect("請設定 MADEDIT_LONGLINE_BENCH_FILE"),
    );

    fn samples(wrap: WrapMode, path: &std::path::Path) {
        let mut open = Vec::new();
        let mut typing = Vec::new();
        let mut caret = Vec::new();
        let mut select = Vec::new();
        let mut scroll = Vec::new();
        let mut click = Vec::new();
        for sample in 0..6 {
            let start = Instant::now();
            let mut h = Harness::builder()
                .allow_missing_glyphs()
                .with_size([1400.0, 900.0])
                .build_eframe(|cc| {
                    let mut app = App::new(cc, vec![path.to_path_buf()], None);
                    app.settings.wrap_mode = wrap;
                    app
                });
            h.run_steps(3);
            if sample >= 1 {
                open.push(start.elapsed());
            }
            for _ in 0..8 {
                let t = Instant::now();
                h.event(Event::Text("x".into()));
                h.run_steps(1);
                if sample >= 1 {
                    typing.push(t.elapsed());
                }
            }
            let t = Instant::now();
            h.key_press(Key::End);
            h.run_steps(1);
            if sample >= 1 {
                caret.push(t.elapsed());
            }
            let t = Instant::now();
            h.key_press_modifiers(Modifiers::SHIFT, Key::End);
            h.run_steps(1);
            if sample >= 1 {
                select.push(t.elapsed());
            }
            let t = Instant::now();
            for _ in 0..5 {
                h.key_press(Key::PageDown);
                h.run_steps(1);
            }
            if sample >= 1 {
                scroll.push(t.elapsed());
            }
            let t = Instant::now();
            h.hover_at(eframe::egui::pos2(600.0, 400.0));
            h.drag_at(eframe::egui::pos2(600.0, 400.0));
            h.drop_at(eframe::egui::pos2(600.0, 400.0));
            h.run_steps(1);
            if sample >= 1 {
                click.push(t.elapsed());
            }
            assert!(
                h.state_mut().doc().version > 0,
                "量測的文件必須實際開啟並編輯"
            );
        }
        for (name, values) in [
            ("open", open),
            ("keystroke", typing),
            ("end", caret),
            ("selection", select),
            ("page_down", scroll),
            ("click", click),
        ] {
            crate::test_support::report_benchmark(&format!("long_line.{wrap:?}.{name}"), values);
        }
    }

    samples(WrapMode::NoWrap, &path);
    samples(WrapMode::ByWindow, &path);
}

/// 自動換行下超長行的視覺列、游標與編輯（涵蓋換行快取與逐行繪製重構）
#[test]
fn test_wrapped_long_line_rows_caret_and_edit() {
    use crate::core::editor::TextPosition;
    use crate::core::settings::WrapMode;
    let mut h = harness();
    h.state_mut().settings.wrap_mode = WrapMode::ByWindow;
    h.event(Event::Paste(format!("{}\n短行", "x".repeat(2000))));
    h.run_steps(3);
    let rows = {
        let tab = h.state_mut().tab_mut();
        tab.view.row_count(&tab.doc.editor)
    };
    assert!(
        rows > 3,
        "2000 字的行自動換行後必須佔多個視覺列，實際 {rows}"
    );
    assert_eq!(
        h.state().doc().editor.lines.len(),
        2,
        "換行不會產生新的邏輯行"
    );

    // 行首往下：應走到同一邏輯行的下一個視覺列，而非第二行
    h.state_mut().doc_mut().editor.set_caret(0, 0);
    h.run_steps(2);
    h.key_press(Key::ArrowDown);
    h.run_steps(2);
    let head = h.state().doc().editor.selection.head;
    assert_eq!(head.line, 0, "第一個視覺列的下方仍是同一行");
    assert!(head.col > 0);

    // 行尾（第 2000 字）往下：應落到短行行尾（水平移動重設記憶欄位）
    h.state_mut().doc_mut().editor.set_caret(0, 2000);
    h.run_steps(2);
    h.key_press(Key::ArrowLeft);
    h.key_press(Key::ArrowRight);
    h.run_steps(2);
    h.key_press(Key::ArrowDown);
    h.run_steps(2);
    assert_eq!(
        h.state().doc().editor.selection.head,
        TextPosition::new(1, 2),
        "行尾的下方是短行行尾"
    );

    // 在超長行中間輸入：換行快取增量更新，內容與游標正確
    h.state_mut().doc_mut().editor.set_caret(0, 1000);
    h.run_steps(1);
    type_text(&mut h, "abc");
    assert_eq!(h.state().doc().editor.lines[0].chars().count(), 2003);
    assert_eq!(
        h.state().doc().editor.selection.head,
        TextPosition::new(0, 1003)
    );
}

#[test]
fn test_typing_enter_backspace_and_undo() {
    let mut h = harness();
    type_text(&mut h, "abc");
    h.key_press(Key::Enter);
    h.run_steps(2);
    type_text(&mut h, "xy");
    h.key_press(Key::Backspace);
    h.run_steps(2);
    assert_eq!(text(&mut h), "abc\nx");
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);
    // Typing and the following backspace form one undo group.
    assert_eq!(text(&mut h), "abc\n");
    assert_eq!(
        h.state().doc().editor.selection.head,
        crate::core::editor::TextPosition::new(1, 0)
    );
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
    h.run_steps(2);
    assert_eq!(text(&mut h), "abc\nx");
    assert_eq!(
        h.state().doc().editor.selection.head,
        crate::core::editor::TextPosition::new(1, 1)
    );
}

#[test]
fn test_ime_preedit_then_commit() {
    let mut h = harness();
    h.event(Event::Ime(ImeEvent::Preedit {
        text: "ㄋㄧˇ".into(),
        active_range_chars: None,
    }));
    h.run_steps(2);
    assert_eq!(text(&mut h), "", "預編輯文字不應寫入文件");
    h.event(Event::Ime(ImeEvent::Commit("你".into())));
    h.run_steps(2);
    assert_eq!(text(&mut h), "你");
}

#[cfg(target_os = "macos")]
#[test]
fn test_macos_navigation_delete_and_undo() {
    let mut h = harness();
    h.event(Event::Paste("  hello world\n第二行".into()));
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::ArrowUp);
    h.run_steps(2);
    assert_eq!(
        h.state_mut().doc().editor.selection.head,
        crate::core::editor::TextPosition::new(0, 0)
    );
    h.key_press_modifiers(Modifiers::COMMAND, Key::ArrowRight);
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::ALT, Key::Backspace);
    h.run_steps(2);
    assert_eq!(text(&mut h), "  hello \n第二行");
    h.key_press_modifiers(Modifiers::COMMAND, Key::Backspace);
    h.run_steps(2);
    assert_eq!(text(&mut h), "\n第二行");
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);
    assert_eq!(text(&mut h), "  hello \n第二行");
    h.key_press_modifiers(Modifiers::COMMAND, Key::ArrowLeft);
    h.run_steps(2);
    assert_eq!(
        h.state_mut().doc().editor.selection.head.col,
        0,
        "⌘← 必須到實際行首"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn test_macos_close_and_quit_preserve_unsaved_document() {
    let mut h = harness();
    type_text(&mut h, "未儲存");
    h.key_press_modifiers(Modifiers::COMMAND, Key::W);
    h.run_steps(2);
    assert!(matches!(
        h.state_mut().confirm,
        Some(Confirm::Close { exit: false, .. })
    ));
    h.state_mut().confirm = None;
    h.key_press_modifiers(Modifiers::COMMAND, Key::Q);
    h.run_steps(2);
    assert!(matches!(
        h.state_mut().confirm,
        Some(Confirm::Close { exit: true, .. })
    ));
    assert_eq!(text(&mut h), "未儲存");
    assert!(!h.state_mut().allow_close);
}

#[test]
fn test_find_bar_selects_match() {
    let mut h = harness();
    type_text(&mut h, "one two one");
    h.key_press_modifiers(Modifiers::COMMAND, Key::F);
    h.run_steps(3);
    assert!(h.state_mut().find.visible);
    h.state_mut().find.query = "two".into();
    h.state_mut().pending.push(C::FindNext);
    h.run_steps(3);
    assert_eq!(h.state_mut().doc().editor.selected_text(), "two");
}

#[test]
fn test_find_bar_counts_and_highlights_matches_live() {
    use egui::accesskit::Role;
    let mut h = harness();
    let s = &mut h.state_mut().settings;
    (s.search_match_case, s.search_whole_word, s.search_regex) = (false, false, false);
    h.state_mut().doc_mut().editor.set_text("one two one\nONE");
    h.state_mut().doc_mut().version += 1;
    h.state_mut().pending.push(C::Find);
    h.run_steps(3);
    type_text(&mut h, "one");
    assert!(h.query_by_label("共 3 個符合").is_some());
    assert!(h.state_mut().tab_mut().view.find_regex.is_some());
    // The search options live in the gear's expandable section: open it, then click.
    h.state_mut().find.options_open = true;
    h.run_steps(2);
    // The options are named switches.
    h.get_by(|n| n.role() == Role::Switch && n.label().as_deref() == Some("區分大小寫"))
        .click();
    h.run_steps(2);
    assert!(h.state_mut().settings.search_match_case);
    assert!(h.query_by_label("共 2 個符合").is_some());
    h.state_mut().pending.push(C::FindNext);
    h.run_steps(3);
    assert!(h.query_by_label("1 / 2").is_some());
    h.state_mut().find.query = "zzz".into();
    h.run_steps(2);
    assert!(h.query_by_label("無結果").is_some());
    h.state_mut().settings.search_regex = true;
    h.state_mut().find.query = "(".into();
    h.run_steps(2);
    assert!(
        h.query_all_by(|n| n.role() == Role::Label
            && n.value().is_some_and(|v| v.starts_with("無效的正規表達式")))
            .next()
            .is_some()
    );
    assert!(h.state_mut().tab_mut().view.find_regex.is_none());
    // Replacing is offered only where it can work.
    h.state_mut().doc_mut().read_only = true;
    h.state_mut().find.replace = true;
    h.run_steps(2);
    assert_eq!(
        h.query_all_by(|n| n.role() == Role::Button
            && n.label().as_deref() == Some("全部取代")
            && n.is_disabled())
            .count(),
        1
    );
    // Closing the bar removes the highlight.
    h.state_mut().find.query = "one".into();
    h.run_steps(2);
    assert!(h.state_mut().tab_mut().view.find_regex.is_some());
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(!h.state_mut().find.visible);
    assert!(h.state_mut().tab_mut().view.find_regex.is_none());
}

/// Open the Replace tab of the find window over `doc`, searching `query` to be replaced by `rep`.
fn replace_tab(h: &mut Harness<'static, App>, doc: &str, query: &str, rep: &str) {
    let s = h.state_mut();
    (
        s.settings.search_match_case,
        s.settings.search_whole_word,
        s.settings.search_regex,
    ) = (false, false, false);
    s.doc_mut().editor.set_text(doc);
    s.doc_mut().version += 1;
    s.find.query = query.into();
    s.find.replacement = rep.into();
    s.find.replace = true;
    s.find.visible = true;
    h.run_steps(3);
}

/// Click into the `n`-th multiline box of the find window (0 = search, 1 = replace).
fn focus_field(h: &mut Harness<'static, App>, n: usize) {
    use egui::accesskit::Role;
    h.query_all_by(|n| n.role() == Role::MultilineTextInput)
        .nth(n)
        .unwrap()
        .click();
    h.run_steps(1);
}

/// Enter in the replace box replaces the match under the caret and then advances, exactly as
/// the Replace button does. Both boxes used to answer the same Enter press, and Find Next ran
/// first, so the match under the caret was skipped and the following one was replaced.
#[test]
fn test_find_window_enter_in_replace_box_replaces_the_current_match() {
    let mut h = harness();
    replace_tab(&mut h, "aa bb aa bb", "aa", "X");
    h.state_mut().pending.push(C::FindNext);
    h.run_steps(2);
    assert_eq!(h.state_mut().doc().editor.selected_text(), "aa");
    focus_field(&mut h, 1);
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(text(&mut h), "X bb aa bb");
    assert_eq!(
        h.state_mut().doc().editor.selected_text(),
        "aa",
        "the next match is selected afterwards"
    );
}

/// Enter in the search box only finds the next match, also on the Replace tab.
#[test]
fn test_find_window_enter_in_search_box_never_replaces() {
    let mut h = harness();
    replace_tab(&mut h, "aa bb aa bb", "aa", "X");
    h.state_mut().pending.push(C::FindNext);
    h.run_steps(2);
    focus_field(&mut h, 0);
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(text(&mut h), "aa bb aa bb");
    assert_eq!(
        h.state_mut().doc().editor.selection.start(),
        crate::core::editor::TextPosition::new(0, 6)
    );
}

/// "Selected text" narrows Replace All to a stream selection. Without one, or with a column
/// selection (not supported), nothing is replaced and a message box reports not found: it
/// never falls through to the whole document. The replaced selection is made the way a user
/// makes it (the user-selection flag), so it arms the scope.
#[test]
fn test_replace_all_in_selection_requires_a_selection() {
    use crate::core::editor::{Selection, TextPosition};
    use egui::accesskit::Role;
    let mut h = harness();
    replace_tab(&mut h, "aa aa\naa aa", "aa", "X");
    h.state_mut().settings.search_scope = crate::core::settings::SearchScope::Selection;
    h.run_steps(2);
    let replace_all_state = |h: &mut Harness<'static, App>, disabled: bool| {
        h.query_all_by(|n| {
            n.role() == Role::Button
                && n.label().as_deref() == Some("全部取代")
                && n.is_disabled() == disabled
        })
        .count()
            == 1
    };
    assert!(
        replace_all_state(&mut h, true),
        "Replace All is disabled without a selection"
    );
    h.state_mut().replace_all();
    assert_eq!(
        text(&mut h),
        "aa aa\naa aa",
        "no selection: nothing is replaced"
    );
    assert!(
        matches!(h.state().confirm, Some(Confirm::Message { .. })),
        "the message box reports the miss"
    );
    h.state_mut().confirm = None;
    // Column selection: unsupported, and still not the whole document.
    h.state_mut().doc_mut().editor.selection =
        Selection::block(TextPosition::new(0, 0), TextPosition::new(1, 2), 0, 2);
    h.run_steps(2);
    assert!(
        replace_all_state(&mut h, true),
        "Replace All is disabled for a column selection"
    );
    h.state_mut().replace_all();
    assert_eq!(
        text(&mut h),
        "aa aa\naa aa",
        "column selection: nothing is replaced"
    );
    h.state_mut().confirm = None;
    // A user stream selection arms the scope and limits the replacement to it.
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 5));
    h.run_steps(2);
    assert!(replace_all_state(&mut h, false));
    h.state_mut().replace_all();
    assert_eq!(text(&mut h), "X X\naa aa");
}

/// Escape closes the history dropdown first; the window itself closes on the next press.
#[test]
fn test_find_window_escape_closes_the_history_dropdown_first() {
    let mut h = harness();
    h.state_mut().settings.recent_finds = vec!["alpha".into()];
    h.state_mut().pending.push(C::Find);
    h.run_steps(3);
    h.state_mut().find.history_open = true;
    h.run_steps(2);
    assert!(h.state_mut().find.history_open);
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(!h.state_mut().find.history_open, "the dropdown closes");
    assert!(
        h.state_mut().find.visible,
        "the window stays open while a dropdown is showing"
    );
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(!h.state_mut().find.visible);
}

/// With the not-found message box open, the first Esc closes the BOX only;
/// the find window stays open and closes on the second Esc.
#[test]
fn test_find_e2e_scope_escape_closes_the_message_box_first_then_the_window() {
    let mut h = harness();
    find_setup(&mut h, "zz zz", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    assert!(
        !h.state_mut().find_next(false),
        "no range: the message box opens"
    );
    assert!(matches!(h.state().confirm, Some(Confirm::Message { .. })));
    assert!(h.state().find.visible, "the find window is still open");
    // Let the box finish its first frame (keys are ignored there).
    h.run_steps(2);
    // First Esc: the message box closes, the window stays.
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(h.state().confirm.is_none(), "the first Esc closes the box");
    assert!(
        h.state().find.visible,
        "the find window survives the first Esc"
    );
    // Second Esc: now the window closes.
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(!h.state().find.visible, "the second Esc closes the window");
}

#[test]
fn test_toggle_theme_command_switches_light_and_dark_like_the_icon() {
    use crate::core::settings::ThemeChoice;
    let mut h = harness();
    let ctx = h.ctx.clone();
    h.state_mut().set_theme(&ctx, ThemeChoice::System);
    h.run_steps(3);
    let mut dark = App::is_dark(&h.ctx);
    for _ in 0..3 {
        h.state_mut().pending.push(C::ToggleTheme);
        h.run_steps(3);
        dark = !dark;
        assert_eq!(App::is_dark(&h.ctx), dark);
        assert_eq!(
            h.state_mut().settings.theme,
            if dark {
                ThemeChoice::Dark
            } else {
                ThemeChoice::Light
            }
        );
        // The icon names the same theme the command switched to.
        let label = format!("介面主題：{}", if dark { "深色" } else { "淺色" });
        assert!(h.query_by_label(&label).is_some(), "{label}");
    }
}

#[test]
fn test_theme_choice_can_return_to_system_and_styles_both_themes() {
    use crate::core::settings::ThemeChoice;
    use eframe::egui;
    let mut h = harness();
    let ctx = h.ctx.clone();
    h.state_mut().set_theme(&ctx, ThemeChoice::Dark);
    h.run_steps(2);
    assert!(App::is_dark(&h.ctx));
    h.state_mut().set_theme(&ctx, ThemeChoice::System);
    h.run_steps(2);
    assert_eq!(h.state_mut().settings.theme, ThemeChoice::System);
    assert_eq!(
        h.ctx.options(|o| o.theme_preference),
        egui::ThemePreference::System
    );
    // Both styles carry the shared look, so a system theme switch mid-session keeps it.
    for theme in [egui::Theme::Light, egui::Theme::Dark] {
        let style = h.ctx.style_of(theme);
        assert_eq!(
            style.visuals.window_corner_radius,
            egui::CornerRadius::same(10)
        );
        // Rows stay as compact as before, so long menus fit without scrolling where they can.
        assert_eq!(style.spacing.item_spacing.y, 3.0);
        assert_eq!(style.spacing.button_padding.y, 2.0);
    }
}

#[test]
fn test_light_selection_stays_visible_in_hex_view() {
    use eframe::egui;
    let h = harness();
    // The hex view paints the selection at 60% over a white background.
    let sel = h
        .ctx
        .style_of(egui::Theme::Light)
        .visuals
        .selection
        .bg_fill
        .gamma_multiply(0.6);
    let over_white = |c: u8| c as f32 + 255.0 * (1.0 - sel.a() as f32 / 255.0);
    assert!(
        over_white(sel.r()) <= 210.0 && over_white(sel.g()) <= 230.0,
        "selection too pale: {sel:?}"
    );
}

#[test]
fn test_options_ok_keeps_theme_picked_from_toolbar() {
    use crate::core::settings::ThemeChoice;
    let mut h = harness();
    h.state_mut().pending.push(C::Options);
    h.run_steps(3);
    // The dialog's draft was taken before this change; OK must not revert it.
    let ctx = h.ctx.clone();
    h.state_mut().set_theme(&ctx, ThemeChoice::Dark);
    h.run_steps(3);
    h.get_by_label("確定").click();
    h.run_steps(3);
    assert!(h.state_mut().dialog.is_none());
    assert_eq!(h.state_mut().settings.theme, ThemeChoice::Dark);
    assert!(App::is_dark(&h.ctx));
}

#[test]
fn test_recent_files_submenu_stays_in_place_near_window_bottom() {
    for height in [500.0, 700.0, 900.0] {
        let mut h = harness();
        h.set_size(egui::vec2(1000.0, height));
        h.state_mut().settings.recent_files = (0..25)
            .map(|i| std::path::PathBuf::from(format!("/tmp/recent-{i:02}.txt")))
            .collect();
        h.run_steps(3);
        h.get_by_label("檔案(F)").click();
        h.run_steps(3);
        h.get_by_label("　 最近使用的檔案").click();
        h.run_steps(5);
        let first = h.get_by_label("1 /tmp/recent-00.txt").rect();
        for _ in 0..20 {
            h.run_steps(1);
            let current = h.get_by_label("1 /tmp/recent-00.txt").rect();
            assert!(
                (current.top() - first.top()).abs() < 1.0,
                "子選單不應在每幀跳動（視窗高度 {height}）：{first:?} → {current:?}"
            );
        }
        // A stable popup must still allow reaching entries below its visible area.
        h.event(Event::PointerMoved(first.center()));
        h.event(Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -2000.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: Modifiers::NONE,
        });
        h.run_steps(15);
        let last = h.get_by_label("25 /tmp/recent-24.txt").rect();
        assert!(
            last.top() >= 0.0 && last.bottom() <= height,
            "捲動後的最後一項應在視窗內：{last:?}，視窗高度 {height}"
        );
    }
}

#[test]
fn test_short_menus_keep_the_shared_minimum_width() {
    let mut h = harness();
    // Help has a single item; without the floor its popup shrank to that item's width.
    h.get_by_label("說明(H)").click();
    h.run_steps(3);
    let help = h.get_by_label_contains("關於").rect().width();
    assert!(help >= 230.0, "Help menu item is only {help} wide");
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    // Submenus (Theme has three short items) share a smaller floor.
    h.get_by_label("檢視(V)").click();
    h.run_steps(3);
    h.get_by_label("　 介面主題").click();
    h.run_steps(3);
    let theme = h.get_by_label("　 深色").rect().width();
    assert!(theme >= 170.0, "Theme submenu item is only {theme} wide");
}

#[test]
fn test_view_menu_groups_display_options_into_submenus() {
    let mut h = harness();
    h.get_by_label("檢視(V)").click();
    h.run_steps(3);
    // Display toggles live in View > Show, not at the top level.
    assert!(h.query_by_label_contains("顯示行號").is_none());
    h.get_by_label("　 顯示").click();
    h.run_steps(3);
    assert!(h.query_by_label_contains("顯示行號").is_some());
    // Word wrap lives in View > Layout and still runs its command.
    h.get_by_label("　 排版").click();
    h.run_steps(3);
    // The toolbar has a same-named button, so match the menu item by its check-mark column.
    h.get_by(|n| {
        n.label()
            .is_some_and(|l| l.starts_with("　 依視窗寬度換行"))
    })
    .click();
    h.run_steps(3);
    assert_eq!(
        h.state_mut().settings.wrap_mode,
        crate::core::settings::WrapMode::ByWindow
    );
}

#[test]
fn test_view_menu_toggles_the_script_output_panel() {
    let mut h = harness();
    assert!(!h.state().runner.show);
    let toggle = |h: &mut Harness<'static, App>| {
        h.get_by_label("檢視(V)").click();
        h.run_steps(3);
        // 選單項目帶勾選欄前綴，面板標題則是純文字，因此排除後者以免同時命中兩個節點。
        h.get_by(|n| {
            n.label()
                .is_some_and(|l| l.contains("運行輸出") && l != "運行輸出")
        })
        .click();
        h.run_steps(3);
    };
    toggle(&mut h);
    assert!(h.state().runner.show, "勾選後應顯示運行輸出面板");
    assert!(h.state().settings.show_script_output, "勾選狀態應寫入設定");
    assert!(h.query_by_label("運行輸出").is_some(), "面板標題應出現");
    toggle(&mut h);
    assert!(!h.state().runner.show, "再次點擊應隱藏面板");
    assert!(
        !h.state().settings.show_script_output,
        "取消勾選也應寫入設定"
    );
    assert!(h.query_by_label("運行輸出").is_none(), "面板標題應消失");
}

/// 關閉面板的 × 與執行腳本（自動開啟）都會改變顯示狀態，設定要跟著記住，
/// 下次啟動沿用最後狀態。
#[test]
fn test_script_output_panel_remembers_its_state() {
    let settings = crate::core::settings::Settings {
        show_script_output: true,
        ..Default::default()
    };
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_pixels_per_point(1.0)
        .with_size([1000.0, 700.0])
        .build_eframe(move |cc| App::with_settings(cc, Vec::new(), None, settings, None));
    h.state_mut().settings.ui_language = crate::core::settings::UiLanguage::ZhTw;
    h.run_steps(3);
    assert!(h.state().runner.show, "上次結束時面板顯示中，重開應沿用");
    assert!(h.query_by_label("運行輸出").is_some());
    // 用面板上的 × 關閉：設定應同步成隱藏（標題欄也有一個「關閉」，取面板內的那個）。
    h.get_by(|n| {
        n.label().is_some_and(|l| l == "關閉") && n.raw_bounds().is_some_and(|r| r.y0 > 100.0)
    })
    .click();
    h.run_steps(3);
    assert!(!h.state().runner.show);
    assert!(!h.state().settings.show_script_output, "× 關閉後設定應同步");
}

#[test]
fn test_quick_controls_move_to_toolbar_when_menu_bar_hidden() {
    use eframe::egui::accesskit::Role;
    let mut h = harness();
    // Wide enough: zoom / theme / quick search sit in the menu bar, toolbar is one row of icons.
    assert!(h.state_mut().quick_in_menubar);
    h.state_mut().settings.show_menubar = false;
    h.run_steps(3);
    assert!(!h.state_mut().quick_in_menubar);
    // Still reachable from the toolbar.
    let ctx = h.ctx.clone();
    h.state_mut()
        .set_theme(&ctx, crate::core::settings::ThemeChoice::Light);
    h.run_steps(3);
    assert_eq!(
        h.query_all_by(
            |n| n.role() == Role::Button && n.label().is_some_and(|l| l.starts_with("介面主題："))
        )
        .count(),
        1
    );
    click_theme_toggle(&mut h);
    assert!(App::is_dark(&h.ctx));
}

/// Clicks the quick-controls theme icon, whose label names the current theme.
fn click_theme_toggle(h: &mut Harness<'static, App>) {
    h.get_by(|n| {
        n.role() == eframe::egui::accesskit::Role::Button
            && n.label().is_some_and(|l| l.starts_with("介面主題："))
    })
    .click();
    h.run_steps(3);
}

#[test]
fn test_saved_theme_is_applied_at_startup() {
    use crate::core::settings::{Settings, ThemeChoice};
    use eframe::egui::{Context, ThemePreference};
    // Built on a plain context: the kittest harness sets its own theme after creating the app,
    // which would hide what startup applied. eframe itself leaves the app's choice alone.
    let start = |theme: ThemeChoice| {
        let ctx = Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let app = App::with_settings(
            &cc,
            Vec::new(),
            None,
            Settings {
                theme,
                ..Settings::default()
            },
            None,
        );
        assert_eq!(app.settings.theme, theme);
        ctx.options(|o| o.theme_preference)
    };
    assert_eq!(start(ThemeChoice::Light), ThemePreference::Light);
    assert_eq!(start(ThemeChoice::Dark), ThemePreference::Dark);
    // Without a settings file the defaults apply, and they follow the system.
    assert_eq!(start(Settings::default().theme), ThemePreference::System);
}

#[test]
fn test_theme_toggle_switches_between_light_and_dark_only() {
    use crate::core::settings::ThemeChoice;
    let mut h = harness();
    let ctx = h.ctx.clone();
    // Following the system (a fresh install), the icon names the theme the system uses.
    h.state_mut().set_theme(&ctx, ThemeChoice::System);
    h.run_steps(3);
    let system_dark = App::is_dark(&h.ctx);
    let name = |dark: bool| format!("介面主題：{}", if dark { "深色" } else { "淺色" });
    // It also says that the theme follows the system, which a click ends.
    let following = format!("{} · 跟隨系統", name(system_dark));
    assert!(h.query_by_label(&following).is_some(), "{following}");
    // Each click flips the shown theme and saves it explicitly; System never comes back.
    for i in 1..=4 {
        click_theme_toggle(&mut h);
        let dark = system_dark ^ (i % 2 == 1);
        assert_eq!(App::is_dark(&h.ctx), dark);
        assert_eq!(
            h.state_mut().settings.theme,
            if dark {
                ThemeChoice::Dark
            } else {
                ThemeChoice::Light
            }
        );
        assert!(h.query_by_label(&name(dark)).is_some());
    }
}

#[test]
fn test_options_window_keeps_its_size_across_tabs() {
    use eframe::egui::accesskit::Role;
    let mut h = harness();
    h.state_mut().pending.push(C::Options);
    h.run_steps(4);
    let window = |h: &Harness<'static, App>| h.get_by_role_and_label(Role::Window, "選項").rect();
    let first = window(&h);
    for tab in ["一般", "編輯", "新文件", "列印", "按鍵", "拼字檢查", "一般"] {
        // By role: the Keys page also lists a "拼字檢查" command.
        h.get_by_role_and_label(Role::Tab, tab).click();
        h.run_steps(4);
        let r = window(&h);
        assert!(
            (r.width() - first.width()).abs() < 1.0 && (r.height() - first.height()).abs() < 1.0,
            "{tab}: {r:?} vs {first:?}"
        );
    }
}

#[test]
fn test_dialog_shortcuts_keep_open_options() {
    let mut h = harness();
    h.state_mut().pending.push(C::Options);
    h.run_steps(3);
    h.get_by_label("編輯").click();
    h.run_steps(3);
    let tab = |h: &mut Harness<'static, App>| match &h.state_mut().dialog {
        Some(Dialog::Options(st)) => Some(st.tab),
        _ => None,
    };
    let edit_tab = tab(&mut h);
    assert!(edit_tab.is_some_and(|t| t != 0));
    // F9 (recent files) and the Options command itself leave the open dialog as it was; a
    // fresh Options dialog would start on the first tab with a new draft.
    h.key_press(egui::Key::F9);
    h.run_steps(3);
    h.state_mut().pending.push(C::Options);
    h.run_steps(3);
    assert_eq!(tab(&mut h), edit_tab);
    // F1 shows the Keys tab, where the shortcuts are listed.
    h.key_press(egui::Key::F1);
    h.run_steps(3);
    assert_eq!(tab(&mut h), Some(super::dialogs::OPTIONS_KEYS_TAB));
}

#[test]
fn test_dialogs_take_the_keyboard_and_answer_enter_and_escape() {
    let mut h = harness();
    h.state_mut().doc_mut().editor.set_text("b\na");
    h.state_mut().doc_mut().version += 1;
    h.run_steps(2);
    // Enter runs the primary action (Sort) instead of typing a newline into the document.
    h.state_mut().pending.push(C::SortOptions);
    h.run_steps(3);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert!(h.state_mut().dialog.is_none());
    assert_eq!(text(&mut h), "a\nb");
    // Typing goes nowhere while a dialog is open, and its Esc leaves the find bar alone.
    h.state_mut().pending.push(C::Find);
    h.run_steps(3);
    h.state_mut().pending.push(C::WordCount);
    h.run_steps(3);
    type_text(&mut h, "x");
    assert_eq!(text(&mut h), "a\nb");
    assert_eq!(h.state_mut().find.query, "");
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(h.state_mut().dialog.is_none());
    assert!(h.state_mut().find.visible);
    // A confirmation on top takes Esc for itself.
    h.state_mut().pending.push(C::WordCount);
    h.run_steps(3);
    h.state_mut().confirm = Some(Confirm::Message {
        title: "t".into(),
        text: "x".into(),
    });
    h.run_steps(3);
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(h.state_mut().confirm.is_none());
    assert!(h.state_mut().dialog.is_some());
    // While Options waits for a shortcut, Esc only cancels the capture.
    h.state_mut().dialog = None;
    h.run_steps(2);
    h.state_mut().pending.push(C::Options);
    h.run_steps(3);
    if let Some(Dialog::Options(st)) = &mut h.state_mut().dialog {
        st.capturing = Some(C::Find);
    }
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(matches!(&h.state_mut().dialog, Some(Dialog::Options(st)) if st.capturing.is_none()));
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(h.state_mut().dialog.is_none());
}

#[test]
fn test_recent_files_list_explains_an_empty_list() {
    let mut h = harness();
    h.state_mut().settings.recent_files.clear();
    h.state_mut().pending.push(C::RecentFilesList);
    h.run_steps(3);
    assert!(h.query_by_label("還沒有最近使用的檔案").is_some());
    h.state_mut().dialog = None;
    h.state_mut().settings.recent_files = vec![std::path::PathBuf::from("/tmp/a.txt")];
    h.run_steps(2);
    h.state_mut().pending.push(C::RecentFilesList);
    h.run_steps(3);
    assert!(h.query_by_label("沒有符合的檔案").is_none());
    // The filter has the keyboard as soon as the list opens.
    type_text(&mut h, "zzz");
    h.run_steps(2);
    assert!(h.query_by_label("沒有符合的檔案").is_some());
}

#[test]
fn test_fixed_size_dialogs_fit_a_small_window() {
    use eframe::egui::accesskit::Role;
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_pixels_per_point(1.0)
        .with_size([500.0, 400.0])
        .build_eframe(|cc| App::new(cc, Vec::new(), None));
    h.state_mut().settings.ui_language = crate::core::settings::UiLanguage::ZhTw;
    h.run_steps(3);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(500.0, 400.0));
    for (cmd, title, button) in [
        (C::Options, "選項", "確定"),
        (C::KeyboardShortcuts, "鍵盤快捷鍵", "關閉"),
    ] {
        h.state_mut().dialog = None;
        h.state_mut().pending.push(cmd);
        h.run_steps(4);
        let window = h.get_by_role_and_label(Role::Window, title).rect();
        // 標題列右上也有一顆「關閉」，對話框內的按鈕要在對話框視窗裡找。
        let footer = dialog(&h)
            .get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some(button))
            .rect();
        assert!(screen.contains_rect(window), "{title}: {window:?}");
        assert!(
            window.contains_rect(footer),
            "{title}: {footer:?} outside {window:?}"
        );
    }
    // Too narrow for two columns: every menu title starts at the same x.
    let lefts: Vec<f32> = ["檔案", "編輯"]
        .iter()
        .filter_map(|t| h.query_by_label(t).map(|n| n.rect().left()))
        .collect();
    assert_eq!(lefts.len(), 2);
    assert!(
        (lefts[0] - lefts[1]).abs() < 1.0,
        "menu titles at x = {lefts:?}"
    );
}

#[test]
fn test_keyboard_shortcuts_dialog_lists_and_filters_bindings() {
    let mut h = harness();
    h.key_press(egui::Key::F1);
    h.run_steps(3);
    assert!(matches!(
        h.state_mut().dialog,
        Some(Dialog::Shortcuts { .. })
    ));
    // Rows scrolled out of view are not in the accessibility tree, so narrow the list first.
    if let Some(Dialog::Shortcuts { filter }) = &mut h.state_mut().dialog {
        *filter = "尋找".into();
    }
    h.run_steps(3);
    let find = h.ctx.format_shortcut(&egui::KeyboardShortcut::new(
        egui::Modifiers::COMMAND,
        egui::Key::F,
    ));
    assert!(dialog(&h).query_by_label("尋找").is_some());
    // Each binding is on its own line of the keys cell.
    let cell = |v: String| v.lines().any(|l| l == find);
    assert_eq!(
        h.query_all_by(|n| n.role() == egui::accesskit::Role::Label && n.value().is_some_and(cell))
            .count(),
        1
    );
    // Spelled-out modifier names match too, whatever symbols the platform shows.
    if let Some(Dialog::Shortcuts { filter }) = &mut h.state_mut().dialog {
        *filter = "ctrl+f".into();
    }
    h.run_steps(3);
    assert!(dialog(&h).query_by_label("尋找").is_some());
    if let Some(Dialog::Shortcuts { filter }) = &mut h.state_mut().dialog {
        *filter = "zzz-no-such-command".into();
    }
    h.run_steps(3);
    assert!(h.query_by_label("沒有符合的快捷鍵").is_some());
    // "Customize" hands over to Options at the Keys tab, whose command filter is shown.
    h.get_by_label("自訂快捷鍵…").click();
    h.run_steps(3);
    assert!(
        matches!(&h.state_mut().dialog, Some(Dialog::Options(st)) if st.tab == super::dialogs::OPTIONS_KEYS_TAB)
    );
    // The Keys page lists the commands, without their menu mnemonics.
    assert!(dialog(&h).query_by_label("新增檔案").is_some());
}

#[test]
fn test_options_rows_use_switches_and_flip_from_their_label() {
    use eframe::egui::accesskit::{Role, Toggled};
    use egui_kittest::kittest::NodeT;
    let mut h = harness();
    h.state_mut().pending.push(C::Options);
    h.run_steps(3);
    h.get_by_label("編輯").click();
    h.run_steps(3);
    let state = |h: &Harness<'static, App>| {
        h.get_by_role_and_label(Role::Switch, "自動縮排")
            .accesskit_node()
            .toggled()
    };
    let before = state(&h);
    assert!(matches!(before, Some(Toggled::True | Toggled::False)));
    // Clicking the row's text flips the switch like clicking the switch itself.
    h.get_by(|n| n.role() == Role::Label && n.value().as_deref() == Some("自動縮排"))
        .click();
    h.run_steps(3);
    assert_ne!(state(&h), before);
    h.get_by_role_and_label(Role::Switch, "自動縮排").click();
    h.run_steps(3);
    assert_eq!(state(&h), before);
    // So does the empty space between the text and the switch.
    let switch = h.get_by_role_and_label(Role::Switch, "自動縮排").rect();
    let gap = egui::pos2(switch.left() - 80.0, switch.center().y);
    for pressed in [true, false] {
        h.event(Event::PointerMoved(gap));
        h.event(Event::PointerButton {
            pos: gap,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    h.run_steps(3);
    assert_ne!(state(&h), before);
}

#[test]
fn test_options_ok_keeps_live_changes_and_drops_stale_capture() {
    use eframe::egui::accesskit::Role;
    let mut h = harness();
    h.state_mut().pending.push(C::Options);
    h.run_steps(3);
    h.get_by_role_and_label(Role::Tab, "編輯").click();
    h.run_steps(3);
    let indent = h.state_mut().settings.auto_indent;
    h.get_by_role_and_label(Role::Switch, "自動縮排").click();
    h.run_steps(3);
    // Meanwhile, outside the dialog: a View toggle and a newly opened file.
    let ruler = !h.state_mut().settings.show_ruler;
    h.state_mut().settings.show_ruler = ruler;
    h.state_mut()
        .settings
        .recent_files
        .insert(0, "/tmp/opened-meanwhile.txt".into());
    // Another dialog cannot replace Options, and the status bar says why.
    h.state_mut().pending.push(C::About);
    h.run_steps(3);
    assert!(matches!(h.state_mut().dialog, Some(Dialog::Options(_))));
    assert!(
        h.state_mut()
            .status
            .as_ref()
            .is_some_and(|(m, _)| m == "請先關閉選項對話框")
    );
    // A key capture started on the Keys page ends when another page is shown.
    h.get_by_role_and_label(Role::Tab, "按鍵").click();
    h.run_steps(3);
    dialog(&h).get_by_label("新增檔案").click();
    h.run_steps(3);
    h.get_by_label("新增快捷鍵…").click();
    h.run_steps(3);
    let capturing = |h: &mut Harness<'static, App>| matches!(&h.state_mut().dialog, Some(Dialog::Options(st)) if st.capturing.is_some());
    assert!(capturing(&mut h));
    h.get_by_role_and_label(Role::Tab, "一般").click();
    h.run_steps(3);
    assert!(!capturing(&mut h));
    h.get_by_role_and_label(Role::Tab, "按鍵").click();
    h.run_steps(3);
    h.get_by_label("新增快捷鍵…").click();
    h.run_steps(3);
    assert!(capturing(&mut h));
    h.state_mut().pending.push(C::EditTheme);
    h.run_steps(3);
    assert!(matches!(&h.state().dialog, Some(Dialog::Options(st))
        if st.tab == super::dialogs::OPTIONS_THEME_TAB && st.capturing.is_none()));
    h.get_by_label("確定").click();
    h.run_steps(3);
    let s = &h.state_mut().settings;
    assert_eq!(s.auto_indent, !indent, "the dialog's change is applied");
    assert_eq!(s.show_ruler, ruler, "the View toggle is not reverted");
    assert_eq!(
        s.recent_files
            .first()
            .map(|p| p.to_string_lossy().into_owned())
            .as_deref(),
        Some("/tmp/opened-meanwhile.txt")
    );
}

#[test]
fn test_keyboard_shortcuts_dialog_lists_menus_in_two_columns() {
    let mut h = harness();
    h.state_mut().pending.push(C::KeyboardShortcuts);
    h.run_steps(4);
    // Menu titles visible at the top of the list; the two columns start at different x.
    let lefts: Vec<f32> = [
        "檔案", "編輯", "搜尋", "檢視", "巨集", "工具", "視窗", "說明",
    ]
    .iter()
    .filter_map(|t| h.query_by_label(t).map(|n| n.rect().left()))
    .collect();
    let (min, max) = lefts
        .iter()
        .fold((f32::MAX, f32::MIN), |(a, b), &x| (a.min(x), b.max(x)));
    assert!(
        lefts.len() >= 2 && max - min > 250.0,
        "menu titles at x = {lefts:?}"
    );
}

#[test]
fn test_keyboard_shortcuts_dialog_lists_the_compare_window_keys() {
    let mut h = harness();
    h.state_mut().pending.push(C::KeyboardShortcuts);
    h.run_steps(3);
    // The compare window's keys have their own section, found by the filter like the others.
    if let Some(Dialog::Shortcuts { filter }) = &mut h.state_mut().dialog {
        *filter = "合併".into();
    }
    h.run_steps(3);
    assert!(
        h.query_by_label("比較視窗").is_some(),
        "the compare window has its own section"
    );
    assert!(
        h.query_by_label_contains("合併到右側（未開啟的檔案會在分頁中開啟")
            .is_some()
    );
    let undo = h
        .ctx
        .format_shortcut(&egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::Z));
    assert_eq!(
        h.query_all_by_label_contains(&format!("可用 {undo} 復原"))
            .count(),
        2,
        "both merge rows name the platform's undo key"
    );
    assert!(h.query_by_label_contains("合併到左側").is_some());
    if let Some(Dialog::Shortcuts { filter }) = &mut h.state_mut().dialog {
        *filter = "差異".into();
    }
    h.run_steps(3);
    assert!(h.query_by_label("下一個差異").is_some() && h.query_by_label("上一個差異").is_some());
    // The section's own name finds all of its keys.
    if let Some(Dialog::Shortcuts { filter }) = &mut h.state_mut().dialog {
        *filter = "比較".into();
    }
    h.run_steps(3);
    assert!(
        h.query_by_label("捲動").is_some() && h.query_by_label_contains("合併到左側").is_some()
    );
}

#[test]
fn test_theme_toggle_stays_in_menu_bar_when_toolbar_hidden() {
    use eframe::egui::accesskit::Role;
    let mut h = harness();
    h.state_mut().settings.show_toolbar = false;
    h.run_steps(3);
    assert!(h.state_mut().quick_in_menubar);
    assert_eq!(
        h.query_all_by(
            |n| n.role() == Role::Button && n.label().is_some_and(|l| l.starts_with("介面主題："))
        )
        .count(),
        1
    );
}

#[test]
fn test_about_dialog_shows_version_and_opens_shortcuts() {
    let mut h = harness();
    h.state_mut().pending.push(C::About);
    h.run_steps(3);
    assert!(
        h.query_by_label_contains(env!("CARGO_PKG_VERSION"))
            .is_some()
    );
    h.get_by_label("複製資訊").click();
    h.run_steps(3);
    assert!(h.query_by_label("已複製").is_some());
    // The confirmation goes away after a moment.
    if let Some(Dialog::About { copied_at }) = &mut h.state_mut().dialog {
        *copied_at = Some(-10.0);
    }
    h.run_steps(3);
    assert!(h.query_by_label("複製資訊").is_some());
    h.get_by_label("鍵盤快捷鍵").click();
    h.run_steps(3);
    assert!(matches!(
        h.state_mut().dialog,
        Some(Dialog::Shortcuts { .. })
    ));
}

#[test]
fn test_options_choice_wins_over_later_toolbar_change() {
    use crate::core::settings::ThemeChoice;
    use eframe::egui::accesskit::Role;
    let mut h = harness();
    h.state_mut().pending.push(C::Options);
    h.run_steps(3);
    // Pick Light inside the dialog (match the radio button, not the View > Theme menu item).
    h.get_by_role_and_label(Role::RadioButton, "淺色").click();
    h.run_steps(3);
    let ctx = h.ctx.clone();
    h.state_mut().set_theme(&ctx, ThemeChoice::Dark);
    h.run_steps(3);
    h.get_by_label("確定").click();
    h.run_steps(3);
    assert_eq!(h.state_mut().settings.theme, ThemeChoice::Light);
    assert!(!App::is_dark(&h.ctx));
}

// macOS only uses Metal (the platform default), so the backend row is hidden there.
#[cfg(not(target_os = "macos"))]
#[test]
fn test_options_graphics_backend_selects_and_applies_on_ok() {
    use crate::core::settings::GraphicsBackend;
    use eframe::egui::accesskit::Role;
    let mut h = harness();
    h.state_mut().pending.push(C::Options);
    h.run_steps(3);
    // Pick Vulkan inside the dialog; the choice only lands in settings on OK.
    h.get_by_role_and_label(Role::RadioButton, "Vulkan").click();
    h.run_steps(3);
    // Until OK the draft has not been applied to the settings.
    assert_eq!(
        h.state_mut().settings.graphics_backend,
        GraphicsBackend::Auto
    );
    h.get_by_label("確定").click();
    h.run_steps(3);
    assert_eq!(
        h.state_mut().settings.graphics_backend,
        GraphicsBackend::Vulkan
    );
    // Switching back to the default must work the same way. Outside Windows the Auto
    // choice is the platform default, so the segment label differs there.
    let default_label = if cfg!(windows) {
        "DirectX 12（預設）"
    } else {
        "自動（預設）"
    };
    h.state_mut().pending.push(C::Options);
    h.run_steps(3);
    h.get_by_role_and_label(Role::RadioButton, default_label)
        .click();
    h.run_steps(3);
    h.get_by_label("確定").click();
    h.run_steps(3);
    assert_eq!(
        h.state_mut().settings.graphics_backend,
        GraphicsBackend::Auto
    );
}

#[cfg(target_os = "macos")]
#[test]
fn test_options_graphics_hides_backend_and_windows_fallback_on_macos() {
    use eframe::egui::accesskit::Role;
    let mut h = harness();
    h.state_mut().pending.push(C::Options);
    h.run_steps(3);
    assert!(h.query_by_label("圖形後端").is_none());
    assert!(
        h.query_by_role_and_label(Role::RadioButton, "自動（預設）")
            .is_none()
    );
    assert!(
        h.query_by_role_and_label(Role::RadioButton, "Vulkan")
            .is_none()
    );
    assert!(h.query_by_label_contains("使用軟體繪製").is_none());
    assert!(h.query_by_label("GPU 偏好").is_some());
}

#[cfg(windows)]
#[test]
fn test_options_graphics_software_fallback_toggles_and_applies_on_ok() {
    use eframe::egui::accesskit::Role;
    let mut h = harness();
    h.state_mut().pending.push(C::Options);
    h.run_steps(3);
    h.get_by_role_and_label(Role::Switch, "使用軟體繪製（備援）")
        .click();
    h.run_steps(3);
    assert!(!h.state_mut().settings.graphics_software_fallback);
    h.get_by_label("確定").click();
    h.run_steps(3);
    assert!(h.state_mut().settings.graphics_software_fallback);
}

#[test]
fn test_options_graphics_shows_gpu_or_unknown() {
    use super::GpuInfo;
    let mut h = harness();
    h.state_mut().gpu = Some(GpuInfo {
        name: "Intel(R) UHD Graphics".into(),
        device_type: "IntegratedGpu".into(),
        backend: "DirectX 12".into(),
    });
    h.state_mut().pending.push(C::Options);
    h.run_steps(3);
    // The GPU line is one label ("目前 GPU：name (device) - backend"); match its full text.
    assert!(
        h.query_by_label_contains("目前 GPU：Intel(R) UHD Graphics (IntegratedGpu) - DirectX 12")
            .is_some()
    );
    h.get_by_label("取消").click();
    h.run_steps(3);
    // Without adapter info (headless start) the dialog says it is unavailable.
    h.state_mut().gpu = None;
    h.state_mut().pending.push(C::Options);
    h.run_steps(3);
    // The GPU line is one label ("目前 GPU：..."), so match a fragment of it.
    assert!(h.query_by_label_contains("（無法取得）").is_some());
}

#[test]
fn test_options_gpu_preference_selects_and_applies_on_ok() {
    use crate::core::settings::GpuPreference;
    let mut h = harness();
    h.state_mut().pending.push(C::Options);
    h.run_steps(3);
    // The combo box button's accessible label is the selected option's text. Pick power
    // saving inside the dialog; the choice only lands in settings on OK.
    h.get_by_label("跟隨系統（預設）").click();
    h.run_steps(3);
    h.get_by_label("省電").click();
    h.run_steps(3);
    // Until OK the draft has not been applied to the settings.
    assert_eq!(h.state_mut().settings.gpu_preference, GpuPreference::System);
    h.get_by_label("確定").click();
    h.run_steps(3);
    assert_eq!(
        h.state_mut().settings.gpu_preference,
        GpuPreference::PowerSaving
    );
    // Switching back to the default must work the same way. The button now reads 省電,
    // so 跟隨系統（預設） only matches the popup's selectable item.
    h.state_mut().pending.push(C::Options);
    h.run_steps(3);
    h.get_by_label("省電").click();
    h.run_steps(3);
    h.get_by_label("跟隨系統（預設）").click();
    h.run_steps(3);
    h.get_by_label("確定").click();
    h.run_steps(3);
    assert_eq!(h.state_mut().settings.gpu_preference, GpuPreference::System);
}

#[test]
fn test_paste_event_inserts_text() {
    let mut h = harness();
    h.event(Event::Paste("貼上\n第二行".into()));
    h.run_steps(2);
    assert_eq!(text(&mut h), "貼上\n第二行");
}

#[test]
fn test_close_modified_document_asks_first() {
    let mut h = harness();
    type_text(&mut h, "x");
    h.state_mut().pending.push(C::Close);
    h.run_steps(2);
    assert!(matches!(h.state_mut().confirm, Some(Confirm::Close { .. })));
    assert_eq!(h.state_mut().tabs.len(), 1);
}

#[test]
fn test_quit_keeps_tabs_for_session_and_cancel() {
    let mut h = harness();
    let first = h.state_mut().doc().id;
    h.state_mut().pending.push(C::New);
    h.run_steps(2);
    type_text(&mut h, "保留修改");
    h.state_mut().pending.push(C::Exit);
    h.run_steps(2);
    assert_eq!(h.state_mut().tabs.len(), 2);
    assert_eq!(h.state_mut().tabs[0].doc.id, first);
    h.get_by_label("取消").click();
    h.run_steps(2);
    assert!(!h.state_mut().allow_close);
    assert_eq!(h.state_mut().tabs.len(), 2);
    h.state_mut().pending.push(C::Exit);
    h.run_steps(2);
    h.get_by_label("不儲存").click();
    h.run_steps(2);
    assert!(h.state_mut().allow_close);
    assert_eq!(
        h.state_mut().tabs.len(),
        2,
        "結束前仍須保留分頁供工作階段記錄"
    );
}

#[test]
fn test_close_save_with_second_confirm_still_closes() {
    // 關閉時選「儲存」而存檔需要再確認（檔案已被外部修改）：確認覆寫後仍要完成關閉
    let p = std::env::temp_dir().join(format!("madedit_ui_close_{}.txt", std::process::id()));
    std::fs::write(&p, "old").unwrap();
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size([1000.0, 700.0])
        .build_eframe(|cc| App::with_settings(cc, vec![p.clone()], None, quiet_settings(), None));
    h.run_steps(3);
    type_text(&mut h, "x");
    std::fs::write(&p, "changed outside").unwrap();
    h.state_mut().pending.push(C::Close);
    h.run_steps(2);
    h.get_by_label("儲存").click();
    h.run_steps(2);
    assert!(matches!(
        h.state_mut().confirm,
        Some(Confirm::OverwriteExternal { .. })
    ));
    h.get_by_label("覆寫").click();
    h.run_steps(2);
    assert!(h.state_mut().confirm.is_none());
    assert!(h.state_mut().doc().path.is_none(), "分頁應已關閉");
    assert_eq!(std::fs::read_to_string(&p).unwrap(), "xold");
    let _ = std::fs::remove_file(&p);
}

#[test]
fn test_open_missing_file_asks_to_create_new_file() {
    // 開啟不存在的檔案時要像 Notepad 一樣詢問是否建立新檔；
    // 選擇建立後分頁綁定原路徑，存檔會真的把檔案寫出來
    let p = std::env::temp_dir().join(format!("madedit_ui_create_{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&p);
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size([1000.0, 700.0])
        .build_eframe(|cc| App::with_settings(cc, vec![p.clone()], None, quiet_settings(), None));
    h.state_mut().settings.ui_language = crate::core::settings::UiLanguage::ZhTw;
    h.run_steps(3);
    assert!(
        matches!(h.state_mut().confirm, Some(Confirm::CreateNew { .. })),
        "檔案不存在時應詢問是否建立"
    );
    h.get_by_label("建立").click();
    h.run_steps(2);
    assert!(h.state_mut().confirm.is_none());
    assert_eq!(
        h.state_mut().doc().path.as_deref(),
        Some(p.as_path()),
        "建立後分頁應綁定原路徑"
    );
    h.state_mut().pending.push(C::Save);
    h.run_steps(3);
    assert!(p.exists(), "存檔後檔案應真的被建立");
    let _ = std::fs::remove_file(&p);
}

#[test]
fn test_open_missing_file_cancel_creates_nothing() {
    // 取消建立時不得新增分頁，也不得在磁碟上留下檔案
    let p = std::env::temp_dir().join(format!(
        "madedit_ui_create_cancel_{}.txt",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&p);
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size([1000.0, 700.0])
        .build_eframe(|cc| App::with_settings(cc, vec![p.clone()], None, quiet_settings(), None));
    h.state_mut().settings.ui_language = crate::core::settings::UiLanguage::ZhTw;
    h.run_steps(3);
    let before = h.state_mut().tabs.len();
    h.get_by_label("取消").click();
    h.run_steps(2);
    assert!(h.state_mut().confirm.is_none());
    assert_eq!(h.state_mut().tabs.len(), before, "取消建立不得新增分頁");
    assert!(!p.exists());
}

#[test]
fn test_mode_switch_keeps_content() {
    let mut h = harness();
    type_text(&mut h, "hello");
    h.state_mut().pending.push(C::HexMode);
    h.run_steps(2);
    h.state_mut().pending.push(C::TextMode);
    h.run_steps(2);
    assert_eq!(text(&mut h), "hello");
}

#[test]
fn test_switch_tab_by_number_shortcut() {
    let mut h = harness();
    h.state_mut().pending.push(C::New);
    h.state_mut().pending.push(C::New);
    h.run_steps(2);
    assert_eq!(h.state_mut().tabs.len(), 3);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Num1);
    h.run_steps(2);
    assert_eq!(h.state_mut().active, 0);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Num9);
    h.run_steps(2);
    assert_eq!(h.state_mut().active, 2, "第 9 個快捷鍵切至最後一個分頁");
    h.key_press_modifiers(Modifiers::COMMAND, Key::Num5);
    h.run_steps(2);
    assert_eq!(h.state_mut().active, 2, "分頁不存在時不動作");
}

/// 左鍵雙擊分頁標題即關閉該分頁；有未儲存的變更時仍先詢問，不能直接丟棄內容。
#[test]
fn test_double_clicking_a_tab_title_closes_that_tab() {
    use eframe::egui::PointerButton;
    use egui::accesskit::Role;
    // 每幀 50ms：兩次點擊相距 50ms，落在 egui 的雙擊判定時間內。
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_pixels_per_point(1.0)
        .with_step_dt(0.05)
        .with_size([1000.0, 700.0])
        .build_eframe(|cc| App::new(cc, Vec::new(), None));
    h.state_mut().settings.ui_language = crate::core::settings::UiLanguage::ZhTw;
    h.run_steps(3);
    h.state_mut().pending.push(C::New);
    h.run_steps(3);
    assert_eq!(h.state().tabs.len(), 2);
    // 對同一個標題連按兩次左鍵（每次 press/release 一幀）。未命名文件的名稱帶文件編號，
    // 整份測試共用的行程裡編號不固定，所以一律從目前狀態取名稱。
    let double_click = |h: &mut Harness<'static, App>, label: &str| {
        let at = h
            .get_by(|n| n.role() == Role::Tab && n.label().as_deref() == Some(label))
            .rect()
            .center();
        for _ in 0..2 {
            for pressed in [true, false] {
                h.event(Event::PointerButton {
                    pos: at,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::default(),
                });
            }
            h.run_steps(1);
        }
        h.run_steps(2);
    };
    let first = h.state().tabs[0].doc.display_name();
    // 單擊只切換分頁，不得關閉；等雙擊視窗過期後再測雙擊。
    h.get_by(|n| n.role() == Role::Tab && n.label().as_deref() == Some(first.as_str()))
        .click();
    h.run_steps(8);
    assert_eq!(h.state().tabs.len(), 2, "單擊分頁標題不得關閉分頁");
    double_click(&mut h, &first);
    assert_eq!(h.state().tabs.len(), 1, "雙擊分頁標題應關閉該分頁");
    // 有未儲存的變更時，雙擊只開啟確認，不得直接關閉。
    type_text(&mut h, "修改");
    assert_eq!(h.state().tabs.len(), 1);
    let dirty = format!("{} *", h.state().doc().display_name());
    double_click(&mut h, &dirty);
    assert!(h.state().confirm.is_some(), "有未儲存的變更時雙擊應先詢問");
    assert_eq!(h.state().tabs.len(), 1, "確認前不得關閉分頁");
    assert_eq!(text(&mut h), "修改", "內容不得被丟棄");
}

#[cfg(unix)]
#[test]
fn test_replace_in_files_skips_opened_file_via_symlink_alias() {
    // 以符號連結別名指定資料夾時，已開啟的檔案仍須只在記憶體中取代、不寫入磁碟
    let base = std::env::temp_dir().join(format!("madedit_ui_fif_{}", std::process::id()));
    let real = base.join("real");
    let alias = base.join("alias");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&real).unwrap();
    std::os::unix::fs::symlink(&real, &alias).unwrap();
    let opened = real.join("opened.txt");
    let closed = real.join("closed.txt");
    std::fs::write(&opened, "old").unwrap();
    std::fs::write(&closed, "old").unwrap();

    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size([1000.0, 700.0])
        .build_eframe(|cc| App::new(cc, vec![opened.clone()], None));
    h.run_steps(3);
    h.state_mut().settings.find_in_files.directory = alias.to_string_lossy().into_owned();
    h.state_mut()
        .start_find_in_files("old".into(), Some("new".into()));
    for _ in 0..200 {
        h.run_steps(1);
        if !h.state_mut().fif.running {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(!h.state_mut().fif.running);
    assert_eq!(h.state_mut().doc().text(), "new");
    assert_eq!(
        std::fs::read_to_string(&opened).unwrap(),
        "old",
        "已開啟的檔案不可被背景寫入"
    );
    assert_eq!(std::fs::read_to_string(&closed).unwrap(), "new");
    let _ = std::fs::remove_dir_all(&base);
}

/// Find in Files results: matches grouped under foldable file rows, each opening its match;
/// the header and the per-file notes are translated text built from the outcome.
#[test]
fn test_find_in_files_results_group_files_and_report_replacements() {
    use egui::accesskit::Role;
    let dir = std::env::temp_dir().join(format!("madedit_ui_fif_panel_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let a = dir.join("a.txt");
    std::fs::write(&a, "foo\n  bar foo\n").unwrap();
    std::fs::write(dir.join("b.txt"), "x foo\n").unwrap();
    std::fs::write(dir.join("c.txt"), "none\n").unwrap();

    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size([1000.0, 700.0])
        .build_eframe(|cc| App::new(cc, vec![], None));
    // Labels are matched in Traditional Chinese, whatever the machine's locale
    h.state_mut().settings.ui_language = crate::core::settings::UiLanguage::ZhTw;
    h.run_steps(3);
    let run = |h: &mut Harness<'_, App>, replace: Option<&str>| {
        let opts = &mut h.state_mut().settings.find_in_files;
        opts.directory = dir.to_string_lossy().into_owned();
        opts.opened_files_only = false;
        opts.file_filter = "*.txt".into();
        opts.exclude_filter.clear();
        h.state_mut()
            .start_find_in_files("foo".into(), replace.map(str::to_owned));
        for _ in 0..200 {
            h.run_steps(1);
            if !h.state_mut().fif.running {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        h.run_steps(2);
    };
    let has = |h: &Harness<'_, App>, role: Role, name: &str| {
        h.query_all_by(|n| {
            n.role() == role
                && (n.label().as_deref() == Some(name) || n.value().as_deref() == Some(name))
        })
        .count()
            > 0
    };

    run(&mut h, None);
    assert!(has(&h, Role::Label, "3 筆結果，共掃描 3 個檔案"));
    for row in ["a.txt (2)", "b.txt (1)", "1: foo", "2: bar foo", "1: x foo"] {
        assert!(has(&h, Role::Button, row), "missing row {row}");
    }

    h.get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some("a.txt (2)"))
        .click();
    h.run_steps(2);
    assert!(
        !has(&h, Role::Button, "2: bar foo"),
        "a folded file hides its matches"
    );
    assert!(has(&h, Role::Button, "1: x foo"), "other files stay open");
    h.state_mut().pending.push(C::CollapseAllResults);
    h.run_steps(2);
    assert!(!has(&h, Role::Button, "1: x foo") && !has(&h, Role::Button, "2: bar foo"));
    h.state_mut().pending.push(C::CollapseAllResults);
    h.run_steps(2);

    h.get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some("2: bar foo"))
        .click();
    h.run_steps(3);
    let doc = h.state_mut().doc();
    assert_eq!(
        doc.path.as_deref().map(|p| p.canonicalize().unwrap()),
        Some(a.canonicalize().unwrap())
    );
    let sel = doc.editor.selection;
    assert_eq!((sel.anchor.line, sel.anchor.col, sel.head.col), (1, 6, 9));

    // a.txt is open now, so only b.txt is written; the opened copy is replaced in memory.
    run(&mut h, Some("baz"));
    assert!(has(&h, Role::Label, "共掃描 3 個檔案 · 已取代 3 處"));
    assert!(has(&h, Role::Button, "a.txt: 已取代 2 處"));
    assert!(has(&h, Role::Button, "b.txt: 已取代 1 處"));
    assert_eq!(h.state_mut().doc().text(), "baz\n  bar baz\n");
    assert_eq!(
        std::fs::read_to_string(dir.join("b.txt")).unwrap(),
        "x baz\n"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Markdown 預覽：並排顯示時，編輯區捲動後預覽會記錄同步的行號，且錨點隨內容量得
#[test]
fn test_markdown_preview_follows_editor_scroll() {
    let dir = std::env::temp_dir().join(format!("madedit-mdsync-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("long.md");
    let body: String = (0..150)
        .map(|i| format!("## 標題 {i}\n\n段落 {i}\n\n"))
        .collect();
    std::fs::write(&p, body).unwrap();
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size([1000.0, 700.0])
        .build_eframe(|cc| App::with_settings(cc, vec![p.clone()], None, quiet_settings(), None));
    h.run_steps(3);
    h.state_mut().pending.push(super::C::PreviewMarkdown);
    h.run_steps(2);
    // 改為並排，檢查預覽的實際位置與來源錨點。
    h.state_mut()
        .tab_mut()
        .md_preview
        .as_mut()
        .unwrap()
        .set_placement(super::mdpreview::Placement::Right);
    h.run_steps(5);
    {
        let pv = h
            .state_mut()
            .tab_mut()
            .md_preview
            .as_ref()
            .expect("預覽未開啟");
        assert!(pv.anchors.len() > 100, "錨點數 {}", pv.anchors.len());
        // 錨點 y 應隨行號遞增
        assert!(
            pv.anchors
                .windows(2)
                .all(|w| w[0].0 <= w[1].0 && w[0].1 <= w[1].1)
        );
        assert_eq!(pv.synced_line, Some(0));
    }
    h.state_mut().tab_mut().view.top_row = 200;
    h.run_steps(5);
    assert_eq!(
        h.state_mut()
            .tab_mut()
            .md_preview
            .as_ref()
            .unwrap()
            .synced_line,
        Some(200)
    );
    let pv = h.state_mut().tab_mut().md_preview.as_ref().unwrap();
    let expected = pv.anchors.iter().find(|a| a.0 == 200).unwrap().1;
    assert!(
        (pv.scroll_position.0 - expected.min(pv.scroll_position.1)).abs() < 1.0,
        "須實際捲到來源區塊，不能只更新同步行號"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_markdown_preview_scrolls_within_wrapped_editor_line() {
    use super::mdpreview::Placement;
    use crate::core::settings::WrapMode;
    let mut h = harness();
    h.state_mut().doc_mut().syntax = "Markdown".into();
    h.state_mut()
        .doc_mut()
        .editor
        .set_text(&format!("{}\n\n結尾\n", "long text ".repeat(1000)));
    h.state_mut().doc_mut().version += 1;
    h.state_mut().settings.wrap_mode = WrapMode::ByWindow;
    h.state_mut().pending.push(C::PreviewAuto);
    h.run_steps(3);
    h.state_mut()
        .tab_mut()
        .md_preview
        .as_mut()
        .unwrap()
        .set_placement(Placement::Right);
    h.run_steps(5);
    h.state_mut().tab_mut().view.top_row = 10;
    h.run_steps(5);
    let tab = h.state_mut().tab_mut();
    let (line, fraction) = tab.view.top_line(&tab.doc.editor);
    assert_eq!(line, 0);
    assert!(fraction > 0.0);
    assert!(
        tab.md_preview.as_ref().unwrap().scroll_position.0 > 10.0,
        "同一邏輯行內的換行也須推進預覽"
    );
}

/// 直接送入滾輪事件，驗證實際互動與平滑捲動的後續幀，而非直接修改預覽狀態。
fn scroll_preview(h: &mut Harness<'static, App>, delta: f32) {
    let rect = h.state_mut().tab_mut().md_preview.as_ref().unwrap().rect;
    h.hover_at(eframe::egui::pos2(rect.center().x, rect.bottom() - 80.0));
    h.run_steps(1);
    h.event(Event::MouseWheel {
        unit: eframe::egui::MouseWheelUnit::Point,
        delta: eframe::egui::vec2(0.0, delta),
        phase: eframe::egui::TouchPhase::Move,
        source: eframe::egui::MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(30);
}

#[test]
fn test_markdown_preview_scrolls_editor_without_feedback_or_selection_change() {
    use super::mdpreview::Placement;
    use crate::core::editor::{Selection, TextPosition};
    for placement in [Placement::Right, Placement::Bottom, Placement::Tab] {
        let mut h = harness();
        h.state_mut().doc_mut().syntax = "Markdown".into();
        h.state_mut().doc_mut().editor.set_text(
            &(0..150)
                .map(|i| format!("## Heading {i}\n\nParagraph {i}\n\n"))
                .collect::<String>(),
        );
        h.state_mut().doc_mut().version += 1;
        let selection = Selection::new(TextPosition::new(0, 1), TextPosition::new(2, 3));
        h.state_mut().doc_mut().editor.selection = selection;
        h.state_mut().pending.push(C::PreviewAuto);
        h.run_steps(3);
        h.state_mut()
            .tab_mut()
            .md_preview
            .as_mut()
            .unwrap()
            .set_placement(placement);
        h.run_steps(8);
        scroll_preview(&mut h, -500.0);
        let tab = h.state_mut().tab_mut();
        let first = tab.view.top_row;
        assert!(first > 10, "預覽捲動後須帶動編輯區：{placement:?}, {first}");
        assert_eq!(
            tab.doc.editor.selection, selection,
            "同步不能移動游標或選取"
        );
        let offset = tab.md_preview.as_ref().unwrap().scroll_position.0;
        h.run_steps(15);
        let tab = h.state_mut().tab_mut();
        assert_eq!(tab.view.top_row, first, "閒置後來源位置不能繼續來回變動");
        assert!(
            (tab.md_preview.as_ref().unwrap().scroll_position.0 - offset).abs() < 0.1,
            "預覽不能被整行取整誤差拉回"
        );
        // 接著改由編輯區捲動，確認主導權能立即交回。
        tab.view.top_row = first + 40;
        h.run_steps(5);
        assert_eq!(
            h.state_mut()
                .tab_mut()
                .md_preview
                .as_ref()
                .unwrap()
                .synced_line,
            Some(first + 40)
        );
        h.get_by_label("同步捲動").click();
        h.run_steps(3);
        scroll_preview(&mut h, -400.0);
        assert_eq!(
            h.state_mut().tab_mut().view.top_row,
            first + 40,
            "停用同步後兩側須可各自閱讀"
        );
    }
}

#[test]
fn test_markdown_preview_reverse_scrolls_within_wrapped_line() {
    use super::mdpreview::Placement;
    use crate::core::settings::WrapMode;
    let mut h = harness();
    h.state_mut().doc_mut().syntax = "Markdown".into();
    h.state_mut()
        .doc_mut()
        .editor
        .set_text(&format!("{}\n\nend\n", "long text ".repeat(1000)));
    h.state_mut().doc_mut().version += 1;
    h.state_mut().settings.wrap_mode = WrapMode::ByWindow;
    h.state_mut().pending.push(C::PreviewAuto);
    h.run_steps(3);
    h.state_mut()
        .tab_mut()
        .md_preview
        .as_mut()
        .unwrap()
        .set_placement(Placement::Right);
    h.run_steps(8);
    scroll_preview(&mut h, -700.0);
    let tab = h.state_mut().tab_mut();
    let (line, fraction) = tab.view.top_line(&tab.doc.editor);
    assert_eq!(line, 0);
    assert!(
        fraction > 0.0 && tab.view.top_row > 0,
        "長段落內須帶動來源的換行列"
    );
    let before = tab.md_preview.as_ref().unwrap().scroll_position.0;
    h.run_steps(15);
    assert!(
        (h.state_mut()
            .tab_mut()
            .md_preview
            .as_ref()
            .unwrap()
            .scroll_position
            .0
            - before)
            .abs()
            < 0.1
    );
}

/// Markdown 預覽：切成左右／上下並排時各佔一半，拖曳後須保留新的尺寸。
#[test]
fn test_markdown_preview_docks_at_half_size() {
    use super::mdpreview::Placement;
    let dir = std::env::temp_dir().join(format!("madedit-mddock-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("dock.md");
    // 內含寬圖表，確認內容不會把面板撐大
    let table = format!(
        "\n| {} |\n| {} |\n| {} |\n",
        ["欄位"; 12].join(" | "),
        ["---"; 12].join(" | "),
        ["LongUnbrokenCellValue"; 12].join(" | ")
    );
    std::fs::write(&p, format!("# 標題\n\n```mermaid\nflowchart LR\n  A[很長很長的節點一] --> B[很長很長的節點二] --> C[很長很長的節點三] --> D[很長很長的節點四]\n```\n{table}")).unwrap();
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size([1000.0, 700.0])
        .build_eframe(|cc| App::with_settings(cc, vec![p.clone()], None, quiet_settings(), None));
    h.run_steps(3);
    h.state_mut().pending.push(super::C::PreviewMarkdown);
    h.run_steps(3);
    let mut half_y = 0.0;
    for placement in [Placement::Right, Placement::Bottom, Placement::Right] {
        h.get_by_label(if placement == Placement::Right {
            "左右並排"
        } else {
            "上下並排"
        })
        .click();
        h.run_steps(8);
        // 模擬原生預覽關閉後，主視窗才收到新的可用尺寸；仍須重新平分。
        h.set_size(eframe::egui::vec2(900.0, 650.0));
        h.run_steps(4);
        let resized = h
            .get_by_role_and_label(eframe::egui::accesskit::Role::Splitter, "Resize panel")
            .rect();
        if placement == Placement::Right {
            assert!((resized.center().x - 450.0).abs() < 1.0);
        }
        h.set_size(eframe::egui::vec2(1000.0, 700.0));
        h.run_steps(4);
        let handle = h
            .get_by_role_and_label(eframe::egui::accesskit::Role::Splitter, "Resize panel")
            .rect();
        let pv = h.state_mut().tab_mut().md_preview.as_ref().unwrap();
        let (w, hgt) = (pv.rect.width(), pv.rect.height());
        if placement == Placement::Right {
            assert!((w - 500.0).abs() < 20.0, "左右並排寬度 {w}");
            assert!((handle.center().x - 500.0).abs() < 1.0, "分隔線應在正中央");
            half_y = handle.center().y;
        } else {
            assert!(
                hgt > 200.0 && hgt < 400.0 && w > 900.0,
                "上下並排 {w}x{hgt}"
            );
            assert!(
                (handle.center().y - half_y).abs() < 1.0,
                "上下並排分隔線應在可用高度中央"
            );
        }
        // 第二次拖曳幅度不同，留下非一半的尺寸，再驗證切換擺放方式時確實重設。
        for direction in [1.0, -1.5] {
            let before = h.state_mut().tab_mut().md_preview.as_ref().unwrap().rect;
            let handle = h
                .get_by_role_and_label(eframe::egui::accesskit::Role::Splitter, "Resize panel")
                .rect();
            // 從分隔線中央抓取，才能抓到與編輯區捲軸重疊的回歸問題。
            let start = handle.center();
            let end = start
                + direction
                    * if placement == Placement::Right {
                        eframe::egui::vec2(100.0, 0.0)
                    } else {
                        eframe::egui::vec2(0.0, 70.0)
                    };
            h.hover_at(start);
            h.drag_at(start);
            h.run_steps(2);
            if direction > 0.0 {
                h.hover_at(end);
                h.run_steps(3);
                h.drop_at(end);
            } else {
                // Harness 的 event() 會將各事件拆成不同幀；直接寫入 RawInput，
                // 才能重現 Computer Use 的「移動與放開同幀」。
                h.input_mut().events.extend([
                    Event::PointerMoved(end),
                    Event::PointerButton {
                        pos: end,
                        button: eframe::egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: Modifiers::NONE,
                    },
                ]);
            }
            h.run_steps(8);
            // 文件更新與圖表重新排版後，也不能覆蓋使用者調整的大小。
            h.state_mut().doc_mut().version += 1;
            h.run_steps(8);
            let after = h.state_mut().tab_mut().md_preview.as_ref().unwrap().rect;
            let (before_size, after_size, delta) = if placement == Placement::Right {
                (before.width(), after.width(), end.x - start.x)
            } else {
                (before.height(), after.height(), end.y - start.y)
            };
            assert!(
                (before_size - after_size).abs() > 40.0,
                "拖曳應改變面板大小：{placement:?}, {before_size} → {after_size}"
            );
            assert!(
                (before_size - delta - after_size).abs() < 2.0,
                "放開後不能彈回：{placement:?}, 預期 {}，實際 {after_size}",
                before_size - delta
            );
        }
        let manual = h.state_mut().tab_mut().md_preview.as_ref().unwrap().rect;
        h.set_size(eframe::egui::vec2(1100.0, 760.0));
        h.run_steps(5);
        let resized = h.state_mut().tab_mut().md_preview.as_ref().unwrap().rect;
        let difference = if placement == Placement::Right {
            manual.width() - resized.width()
        } else {
            manual.height() - resized.height()
        };
        assert!(
            difference.abs() < 2.0,
            "使用者調整後，主視窗改變大小也不能強制改回一半"
        );
        h.set_size(eframe::egui::vec2(1000.0, 700.0));
        h.run_steps(5);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_backspace_wrapped_selection_does_not_panic() {
    // 自動換行時刪除多行選取：同一幀內換行快取須先更新再繪製，否則以舊的斷行位置索引新內容而 panic
    use crate::core::editor::{Selection, TextPosition};
    use crate::core::settings::WrapMode;
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size([400.0, 700.0])
        .build_eframe(|cc| App::new(cc, Vec::new(), None));
    h.run_steps(3);
    h.state_mut().settings.wrap_mode = WrapMode::ByWindow;
    let long = "word ".repeat(60);
    h.state_mut()
        .doc_mut()
        .editor
        .set_text(&format!("{long}\n{long}\n\nend"));
    h.state_mut().doc_mut().version += 1;
    h.run_steps(2);
    h.state_mut().doc_mut().editor.selection =
        Selection::new(TextPosition::new(0, 0), TextPosition::new(2, 0));
    h.run_steps(2);
    h.key_press(Key::Backspace);
    h.run_steps(2);
    assert_eq!(text(&mut h), "\nend");
}

/// Markdown 預覽屬於各自的分頁：切到別的分頁就不顯示，切回來仍保留原本的擺放方式
#[test]
fn test_markdown_preview_follows_active_tab() {
    use super::mdpreview::Placement;
    let dir = std::env::temp_dir().join(format!("madedit-mdtab-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (a, b) = (dir.join("a.md"), dir.join("b.md"));
    std::fs::write(&a, "# A\n").unwrap();
    std::fs::write(&b, "# B\n").unwrap();
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size([1000.0, 700.0])
        .build_eframe(|cc| App::with_settings(cc, vec![a, b], None, quiet_settings(), None));
    h.run_steps(3);
    h.state_mut().activate(0);
    h.state_mut().pending.push(C::PreviewAuto);
    h.run_steps(3);
    h.state_mut()
        .tab_mut()
        .md_preview
        .as_mut()
        .unwrap()
        .set_placement(Placement::Right);
    h.run_steps(3);
    h.state_mut().pending.push(C::NextWindow);
    h.run_steps(3);
    assert_eq!(h.state_mut().active, 1);
    assert!(
        h.state_mut().tab_mut().md_preview.is_none(),
        "另一個分頁不應顯示預覽"
    );
    h.state_mut().pending.push(C::NextWindow);
    h.run_steps(3);
    let pv = h
        .state_mut()
        .tab_mut()
        .md_preview
        .as_ref()
        .expect("切回後應恢復預覽");
    assert_eq!(pv.placement, Placement::Right);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 預覽分頁共享來源、支援切換與關閉，且不能新增原生視窗或修改隱藏的來源。
#[test]
fn test_markdown_preview_tab_reuses_source_and_never_opens_a_viewport() {
    let mut h = harness();
    h.state_mut().doc_mut().syntax = "Markdown".into();
    type_text(&mut h, "# Preview heading");
    let source_id = h.state().doc().id;
    let source_name = format!("{} *", h.state().doc().display_name());
    let preview_name = format!("{} — Markdown 預覽", h.state().doc().display_name());
    h.state_mut().pending.push(C::PreviewAuto);
    h.run_steps(5);
    assert!(h.state().is_preview_tab());
    assert_eq!(h.state().tabs.len(), 1, "預覽不得複製來源文件");
    assert_eq!(h.state().tab_pages(), vec![(0, false), (0, true)]);
    assert_eq!(
        h.output().viewport_output.len(),
        1,
        "預覽不能建立額外原生視窗"
    );
    h.get_by_label(&preview_name);
    h.get_by_label("Preview heading");
    // 預覽分頁不能讓貼上、輸入或復原修改隱藏中的來源文件。
    h.event(Event::Paste("should not edit".into()));
    type_text(&mut h, "should not edit");
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);
    assert_eq!(text(&mut h), "# Preview heading");
    h.get_by_label(&source_name).click();
    h.run_steps(3);
    assert!(!h.state().is_preview_tab());
    type_text(&mut h, " updated");
    h.get_by_label(&preview_name).click();
    h.run_steps(5);
    h.get_by_label("Preview heading updated");
    // 再點一次「預覽」＝關閉目前分頁預覽，且不影響全域開檔自動預覽設定
    h.state_mut().pending.push(C::PreviewAuto);
    h.run_steps(3);
    assert!(!h.state().is_preview_tab());
    assert!(h.state_mut().tab_mut().md_preview.is_none());
    assert!(
        !h.state().settings.auto_preview,
        "切換單次預覽不得改寫開檔自動預覽設定"
    );
    // 再勾選：重新開啟預覽，且不會複製來源文件
    h.state_mut().pending.push(C::PreviewAuto);
    h.run_steps(3);
    assert!(h.state().is_preview_tab());
    assert_eq!(h.state().tab_pages().len(), 2, "重複開啟只選取既有預覽");
    h.state_mut().pending.push(C::PreviewAuto);
    h.run_steps(3);
    assert!(!h.state().is_preview_tab());
    h.state_mut().pending.push(C::PreviewAuto);
    h.run_steps(3);
    assert!(h.state().is_preview_tab(), "切換分頁須包含預覽");
    h.state_mut().pending.push(C::Close);
    h.run_steps(3);
    assert!(!h.state().is_preview_tab());
    assert!(h.state_mut().tab_mut().md_preview.is_none());
    assert_eq!(h.state().doc().id, source_id);
    assert!(h.state().doc().is_modified());
    assert_eq!(text(&mut h), "# Preview heading updated");
    assert!(
        h.state().confirm.is_none(),
        "關閉預覽不應關閉或詢問儲存來源"
    );
}

/// 在分頁與並排間切換，並確認關閉來源時不留下預覽，也不影響其他文件。
#[test]
fn test_markdown_preview_tab_layout_and_document_lifetime() {
    let mut h = harness();
    h.state_mut().doc_mut().syntax = "Markdown".into();
    type_text(&mut h, "# First");
    let first_id = h.state().doc().id;
    h.state_mut().pending.push(C::PreviewAuto);
    h.run_steps(4);
    h.get_by_label("左右並排").click();
    h.run_steps(5);
    assert!(!h.state().is_preview_tab());
    assert_eq!(h.state().tab_pages().len(), 1);
    h.get_by_label("獨立分頁").click();
    h.run_steps(5);
    assert!(h.state().is_preview_tab());
    assert_eq!(h.state().tab_pages().len(), 2);
    h.state_mut().pending.push(C::New);
    h.run_steps(3);
    h.state_mut().doc_mut().syntax = "Markdown".into();
    type_text(&mut h, "# Second");
    let second_id = h.state().doc().id;
    // 第二份文件直接以方法開啟預覽（此時 md_auto_preview 已為 true，push 會變成取消勾選）
    h.state_mut().preview_markdown();
    h.run_steps(4);
    assert_eq!(h.state().tab_pages().len(), 4);
    assert_eq!(h.output().viewport_output.len(), 1);
    // 關閉別份來源時，仍在閱讀的預覽要跟著原文件，而不是跟著陣列索引。
    h.state_mut().close_now(first_id);
    h.run_steps(3);
    assert!(h.state().is_preview_tab());
    assert_eq!(h.state().doc().id, second_id);
    h.get_by_label("Second");
    h.state_mut().activate(0);
    h.state_mut().close_now(second_id);
    h.run_steps(3);
    assert!(!h.state().is_preview_tab());
    assert!(
        h.state().tabs.is_empty(),
        "關閉最後一個來源後應留下空白工作區，而不是新的未命名文件"
    );
    assert_eq!(
        h.state().tab_pages().len(),
        0,
        "關閉來源必須移除它的預覽分頁"
    );
    assert!(h.state().tabs.iter().all(|t| t.md_preview.is_none()));
}

/// Markdown 預覽只對 Markdown 檔開啟：其他檔案即使以快捷鍵觸發也不會開
#[test]
fn test_markdown_preview_only_for_markdown() {
    let dir = std::env::temp_dir().join(format!("madedit-mdonly-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (txt, md) = (dir.join("a.txt"), dir.join("b.md"));
    std::fs::write(&txt, "# A\n").unwrap();
    std::fs::write(&md, "# B\n").unwrap();
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size([1000.0, 700.0])
        .build_eframe(|cc| App::new(cc, vec![txt, md], None));
    h.run_steps(3);
    h.state_mut().activate(0);
    assert!(!h.state_mut().doc().is_markdown());
    h.state_mut().pending.push(C::PreviewAuto);
    h.run_steps(3);
    assert!(
        h.state_mut().tab_mut().md_preview.is_none(),
        "純文字檔不應開啟預覽"
    );
    h.state_mut().activate(1);
    assert!(h.state_mut().doc().is_markdown());
    // 直接以方法開啟（push 會切換勾選狀態）
    h.state_mut().preview_markdown();
    h.run_steps(3);
    assert!(
        h.state_mut().tab_mut().md_preview.is_some(),
        "Markdown 檔應開啟預覽"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn 另存檔名去除前後空白與結尾句點() {
    use std::path::PathBuf;
    let t = |s: &str| App::trim_file_name(PathBuf::from(s));
    assert_eq!(t("/a/ b.txt"), PathBuf::from("/a/b.txt"));
    assert_eq!(t("/a/b.txt "), PathBuf::from("/a/b.txt"));
    assert_eq!(t("/a/b. "), PathBuf::from("/a/b"));
    assert_eq!(t("/a/ b . . "), PathBuf::from("/a/b"));
    assert_eq!(t("/a/.hidden"), PathBuf::from("/a/.hidden"));
    assert_eq!(t("/a /b.txt"), PathBuf::from("/a /b.txt"));
}

#[test]
fn test_every_dialog_keeps_its_buttons_inside_its_window() {
    // The smallest main window, and a normal one where tall dialogs once clipped their footer.
    for size in [egui::vec2(400.0, 300.0), egui::vec2(1100.0, 720.0)] {
        dialogs_keep_their_buttons_inside(size);
    }
}

fn dialogs_keep_their_buttons_inside(size: egui::Vec2) {
    use eframe::egui::accesskit::Role;
    let quiet = quiet_settings();
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_pixels_per_point(1.0)
        .with_size(size)
        .build_eframe(move |cc| App::with_settings(cc, Vec::new(), None, quiet, None));
    h.state_mut().settings.ui_language = crate::core::settings::UiLanguage::ZhTw;
    h.run_steps(3);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
    let dialogs = [
        (C::SetFont, "確定"),
        (C::PageSetup, "關閉"),
        (C::RecentFilesList, "關閉"),
        (C::ToFullWidthByOptions, "轉換"),
        (C::InsertNumbers, "確定"),
        (C::SortOptions, "排序"),
        (C::FindInFiles, "全部尋找"),
        (C::RunTempMacro, "執行"),
        (C::EditTheme, "確定"),
        (C::SourceFormatter, "關閉"),
        (C::PurgeHistories, "清除"),
        (C::ConvertEncoding, "轉換"),
        (C::WordCount, "關閉"),
        (C::CompareFiles, "比較"),
        (C::WindowList, "關閉清單"),
        (C::About, "確定"),
    ];
    for (cmd, button) in dialogs {
        h.state_mut().dialog = None;
        h.state_mut().pending.push(cmd);
        h.run_steps(4);
        assert!(h.state_mut().dialog.is_some(), "{cmd:?} opened no dialog");
        let windows: Vec<egui::Rect> = h
            .query_all_by(|n| n.role() == Role::Window)
            .map(|n| n.rect())
            .collect();
        let rects: Vec<egui::Rect> = h
            .query_all_by(|n| n.role() == Role::Button && n.label().as_deref() == Some(button))
            .map(|n| n.rect())
            .collect();
        assert!(!rects.is_empty(), "{cmd:?}: no {button} button");
        for r in rects {
            // 標題列右上的視窗按鈕（最小化／最大化／關閉）不在任何對話框視窗內，略過。
            if r.top() < 34.0 {
                continue;
            }
            assert!(
                screen.contains_rect(r),
                "{cmd:?} at {size:?}: {button} at {r:?} is off screen"
            );
            assert!(
                windows.iter().any(|w| w.contains_rect(r)),
                "{cmd:?} at {size:?}: {button} at {r:?} is outside its window {windows:?}"
            );
        }
    }
    // 收藏面板的命名對話框由面板操作開啟，沒有對應命令：直接設定狀態驗證擺放位置
    h.state_mut().dialog = Some(Dialog::FavoriteName {
        target: FavTarget::NewGroup,
        value: String::new(),
        invalid: false,
    });
    h.run_steps(4);
    let windows: Vec<egui::Rect> = h
        .query_all_by(|n| n.role() == Role::Window)
        .map(|n| n.rect())
        .collect();
    let rects: Vec<egui::Rect> = h
        .query_all_by(|n| n.role() == Role::Button && n.label().as_deref() == Some("確定"))
        .map(|n| n.rect())
        .collect();
    assert!(
        !rects.is_empty(),
        "FavoriteName at {size:?}: no 確定 button"
    );
    for r in rects {
        assert!(
            screen.contains_rect(r),
            "FavoriteName at {size:?}: 確定 at {r:?} is off screen"
        );
        assert!(
            windows.iter().any(|w| w.contains_rect(r)),
            "FavoriteName at {size:?}: 確定 at {r:?} is outside its window"
        );
    }
    // Online Update dialog is opened from the banner or manual check; test it directly.
    h.state_mut().updates.set_test_state(
        sample_update_release(),
        crate::core::update::InstallTarget::InPlace {
            kind: crate::core::update::ApplyKind::MacApp,
            target: std::path::PathBuf::from("/Applications/MadEdit.app"),
        },
        None,
    );
    h.state_mut().dialog = Some(Dialog::Update);
    h.run_steps(4);
    let windows: Vec<egui::Rect> = h
        .query_all_by(|n| n.role() == Role::Window)
        .map(|n| n.rect())
        .collect();
    let rects: Vec<egui::Rect> = h
        .query_all_by(|n| n.role() == Role::Button && n.label().as_deref() == Some("下載並更新"))
        .map(|n| n.rect())
        .collect();
    assert!(
        !rects.is_empty(),
        "Update at {size:?}: no 下載並更新 button"
    );
    for r in rects {
        assert!(
            screen.contains_rect(r),
            "Update at {size:?}: 下載並更新 at {r:?} is off screen"
        );
        assert!(
            windows.iter().any(|w| w.contains_rect(r)),
            "Update at {size:?}: 下載並更新 at {r:?} is outside its window {windows:?}"
        );
    }
}

/// Opens a dialog through its command and clicks one of its buttons.
fn click_in_dialog(h: &mut Harness<'static, App>, cmd: C, button: &str) {
    h.state_mut().pending.push(cmd);
    h.run_steps(3);
    h.get_by(|n| n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some(button))
        .click();
    h.run_steps(3);
}

/// The open dialog's window, to search it without matching toolbar buttons of the same name
/// (toolbar icons are named after their commands, like the rows of the shortcut lists).
fn dialog<'t>(h: &'t Harness<'static, App>) -> egui_kittest::Node<'t> {
    h.get_by(|n| n.role() == egui::accesskit::Role::Window && n.parent().is_some())
}

/// Clicks a button of the open dialog or confirmation by its exact label.
fn click_button(h: &mut Harness<'static, App>, label: &str) {
    h.get_by(|n| n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some(label))
        .click();
    h.run_steps(3);
}

#[test]
fn test_clear_history_dialog_clears_and_closes() {
    let mut h = harness();
    h.state_mut().settings.recent_files = vec![std::path::PathBuf::from("/tmp/a.txt")];
    click_in_dialog(&mut h, C::PurgeHistories, "清除");
    assert!(h.state_mut().settings.recent_files.is_empty());
    assert!(h.state_mut().dialog.is_none());
}

#[test]
fn test_full_width_dialog_converts_the_whole_document() {
    let mut h = harness();
    type_text(&mut h, "ab1");
    click_in_dialog(&mut h, C::ToFullWidthByOptions, "轉換");
    assert_eq!(text(&mut h), "ａｂ１");
    assert!(h.state_mut().dialog.is_none());
}

#[test]
fn test_insert_numbers_dialog_inserts_one_per_line() {
    let mut h = harness();
    h.state_mut().settings.numbers.total = 3;
    click_in_dialog(&mut h, C::InsertNumbers, "確定");
    assert_eq!(text(&mut h), "1\n2\n3");
}

#[test]
fn test_sort_dialog_uses_its_options() {
    let mut h = harness();
    h.state_mut().doc_mut().replace_all_text("b\na\nc");
    h.state_mut().settings.sort.descending = true;
    click_in_dialog(&mut h, C::SortOptions, "排序");
    assert_eq!(text(&mut h), "c\nb\na");
}

#[test]
fn test_convert_encoding_dialog_switches_the_encoding() {
    let mut h = harness();
    type_text(&mut h, "abc");
    h.state_mut().pending.push(C::ConvertEncoding);
    h.run_steps(3);
    if let Some(Dialog::ConvertEncoding { encoding, .. }) = &mut h.state_mut().dialog {
        *encoding = "UTF-16LE".into();
    }
    h.run_steps(2);
    click_button(&mut h, "轉換");
    assert_eq!(h.state_mut().doc().encoding.name(), "UTF-16LE");
    assert!(h.state_mut().dialog.is_none());
}

#[test]
fn test_temp_macro_dialog_reports_errors_and_runs_valid_scripts() {
    let mut h = harness();
    h.state_mut().pending.push(C::RunTempMacro);
    h.run_steps(3);
    let run = |h: &mut Harness<'static, App>, source: &str| {
        if let Some(Dialog::TempMacro { script, .. }) = &mut h.state_mut().dialog {
            *script = source.into();
        }
        h.run_steps(2);
        click_button(h, "執行");
    };
    run(&mut h, "not json");
    assert!(matches!(
        h.state_mut().dialog,
        Some(Dialog::TempMacro { error: Some(_), .. })
    ));
    run(&mut h, "[]");
    assert!(h.state_mut().dialog.is_none());
}

#[test]
fn test_theme_editor_has_one_preset_that_follows_appearance() {
    use crate::core::settings::ThemeChoice;
    use egui::accesskit::Role;
    let mut h = harness();
    h.state_mut().settings.theme_preset = "Ocean".into();
    let legacy = C::from_id("menuHighlighting").unwrap();
    assert_eq!(legacy, C::EditTheme);
    h.state_mut().pending.push(legacy);
    h.run_steps(3);
    assert_eq!(h.query_all_by(|n| n.role() == Role::ComboBox).count(), 1);
    assert_eq!(
        h.get_by_role_and_label(Role::ComboBox, "預設配色")
            .value()
            .as_deref(),
        Some("Ocean")
    );
    let ctx = h.ctx.clone();
    for (theme, native) in [
        (ThemeChoice::Light, egui::SystemTheme::Light),
        (ThemeChoice::Dark, egui::SystemTheme::Dark),
    ] {
        h.state_mut().set_theme(&ctx, theme);
        h.step();
        assert!(
            h.output().viewport_output[&egui::ViewportId::ROOT]
                .commands
                .iter()
                .any(|command| {
                    matches!(command, egui::ViewportCommand::SetTheme(value) if *value == native)
                })
        );
    }
    assert_eq!(h.state().settings.theme, ThemeChoice::Dark);
    assert_eq!(h.state().settings.theme_preset, "Ocean");
    let background = |h: &Harness<'static, App>| {
        let editor = h.state().tabs[0].view.text_rect.right_bottom() - egui::vec2(20.0, 20.0);
        let tab = h
            .get_by_role_and_label(Role::Tab, &h.state().doc().display_name())
            .rect()
            .center();
        let fill_at = |pos| {
            h.output()
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    egui::Shape::Rect(rect)
                        if clipped.clip_rect.contains(pos)
                            && rect.rect.contains(pos)
                            && rect.fill != egui::Color32::TRANSPARENT =>
                    {
                        Some(rect.fill)
                    }
                    _ => None,
                })
                .next_back()
                .unwrap()
        };
        let fill = fill_at(editor);
        assert_eq!(fill_at(tab), fill);
        let [r, g, b, _] = fill.to_array();
        (r, g, b)
    };
    assert_eq!(background(&h), (21, 34, 46));
    h.state_mut().set_theme(&ctx, ThemeChoice::System);
    for (system, expected) in [
        (egui::Theme::Light, (238, 245, 241)),
        (egui::Theme::Dark, (21, 34, 46)),
    ] {
        h.input_mut().system_theme = Some(system);
        h.run_steps(3);
        assert_eq!(background(&h), expected);
        assert_eq!(h.state().settings.theme_preset, "Ocean");
    }
}

/// First installed proportional font from a list common on Windows, macOS and Linux.
fn installed_proportional_font(h: &mut Harness<'static, App>) -> Option<String> {
    let families = &h.state_mut().fonts.families;
    [
        "Arial",
        "Segoe UI",
        "Helvetica",
        "DejaVu Sans",
        "Liberation Sans",
        "Noto Sans",
    ]
    .into_iter()
    .find(|f| families.iter().any(|n| n == f))
    .map(str::to_string)
}

/// Proportional layout must draw each glyph at the x the caret and selection use. egui kerns a
/// multi-character run, so a long run drawn as one string drifted from those positions and left
/// a visible gap before the next run (a closing quote after a base64 string).
#[test]
fn test_proportional_text_is_drawn_at_layout_positions() {
    let mut h = harness();
    let Some(font) = installed_proportional_font(&mut h) else {
        eprintln!("skipped: no known proportional font installed");
        return;
    };
    h.state_mut().settings.font_family = font;
    h.state_mut().settings.fixed_width = false;
    h.run_steps(3);
    type_text(&mut h, "\"AVAWAVTo Yo Wa LT=\"");
    h.run_steps(2);
    assert_eq!(text(&mut h), "\"AVAWAVTo Yo Wa LT=\"");
    let rect = h.state_mut().tabs[0].view.text_rect;
    let mut drawn = String::new();
    let mut shapes: Vec<&egui::Shape> = h.output().shapes.iter().map(|c| &c.shape).collect();
    while let Some(shape) = shapes.pop() {
        match shape {
            egui::Shape::Vec(v) => shapes.extend(v.iter()),
            // The first row's glyphs start a fraction of a point above the text area.
            egui::Shape::Text(t)
                if rect.expand(2.0).contains(t.pos)
                    && t.galley.text().chars().any(|c| "AVWTLoaY\"=".contains(c)) =>
            {
                assert_eq!(
                    t.galley.text().chars().count(),
                    1,
                    "run {:?} drawn as one string",
                    t.galley.text()
                );
                drawn.push_str(t.galley.text());
            }
            _ => {}
        }
    }
    assert!(
        drawn.contains('=') && drawn.matches('"').count() == 2,
        "editor text not found among shapes: {drawn:?}"
    );
}

#[test]
fn test_proportional_font_in_fixed_width_mode_offers_to_turn_it_off() {
    let mut h = harness();
    let Some(font) = installed_proportional_font(&mut h) else {
        eprintln!("skipped: no known proportional font installed");
        return;
    };
    assert!(
        !h.state_mut().settings.fixed_width,
        "fixed-width mode is off by default"
    );
    // Off: picking a proportional font asks nothing.
    h.state_mut().settings.font_family = font.clone();
    h.run_steps(3);
    assert!(h.state_mut().confirm.is_none());
    // On: picking it again (after another font) asks to turn the mode off, and the button does.
    h.state_mut().settings.fixed_width = true;
    h.state_mut().settings.font_family = String::new();
    h.run_steps(3);
    h.state_mut().confirm = None;
    h.state_mut().settings.font_family = font;
    h.run_steps(3);
    assert!(matches!(
        h.state_mut().confirm,
        Some(Confirm::ProportionalFont)
    ));
    click_button(&mut h, "關閉等寬模式");
    assert!(h.state_mut().confirm.is_none());
    assert!(!h.state_mut().settings.fixed_width);
}

#[test]
fn test_interface_font_change_does_not_repeat_the_proportional_font_prompt() {
    let mut h = harness();
    let Some(font) = installed_proportional_font(&mut h) else {
        eprintln!("skipped: no known proportional font installed");
        return;
    };
    h.state_mut().settings.fixed_width = true;
    h.state_mut().settings.font_family = font.clone();
    h.run_steps(3);
    assert!(matches!(
        h.state_mut().confirm,
        Some(Confirm::ProportionalFont)
    ));
    // "Keep fixed-width mode": the editor font stays proportional.
    click_button(&mut h, "保持等寬模式");
    assert!(h.state_mut().confirm.is_none());
    assert!(h.state_mut().settings.fixed_width);
    h.state_mut().settings.ui_font_family = font;
    h.run_steps(3);
    assert_eq!(
        h.state().font_applied.as_ref().map(|(_, ui)| ui.as_str()),
        Some(h.state().settings.ui_font_family.as_str()),
        "the interface font was applied"
    );
    assert!(
        h.state_mut().confirm.is_none(),
        "only an editor font change may ask about fixed-width mode"
    );
}

#[test]
fn test_confirmations_keep_their_buttons_on_a_small_window() {
    use eframe::egui::accesskit::Role;
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size([400.0, 300.0])
        .build_eframe(|cc| App::new(cc, Vec::new(), None));
    h.state_mut().settings.ui_language = crate::core::settings::UiLanguage::ZhTw;
    h.run_steps(3);
    let id = h.state_mut().doc().id;
    let path = Some(std::path::PathBuf::from("/tmp/x.txt"));
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0));
    let cases = [
        (
            Confirm::Close {
                ids: vec![id],
                exit: false,
            },
            "儲存",
        ),
        (
            Confirm::SaveLossy {
                id,
                path: path.clone(),
            },
            "仍要存檔",
        ),
        (
            Confirm::SaveUnmappable {
                id,
                path: path.clone(),
                message: "x ".repeat(300),
            },
            "改用 UTF-8 存檔",
        ),
        (
            Confirm::OverwriteExternal {
                id,
                path: path.clone(),
            },
            "覆寫",
        ),
        (Confirm::ReloadModified { id }, "重新載入"),
        (
            Confirm::CreateNew {
                path: std::path::PathBuf::from("/tmp/x-new.txt"),
            },
            "建立",
        ),
        (
            Confirm::Message {
                title: "t".into(),
                text: "long ".repeat(200),
            },
            "確定",
        ),
        (Confirm::ProportionalFont, "關閉等寬模式"),
        (
            Confirm::LargeCompare {
                paths: [path.clone().unwrap(), path.clone().unwrap()],
                binary: false,
                big: path.clone().unwrap(),
            },
            "仍要比較",
        ),
        (
            Confirm::StopScript {
                ids: vec![id],
                exit: true,
                name: "工作批次.nut".to_string(),
            },
            "停止腳本並關閉",
        ),
        (
            Confirm::StopScript {
                ids: vec![id],
                exit: true,
                name: "a-very-long-script-file-name-with-many-words-inside.nut".to_string(),
            },
            "停止腳本並關閉",
        ),
    ];
    for (confirm, button) in cases {
        h.state_mut().confirm = Some(confirm);
        h.run_steps(4);
        let r = h
            .get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some(button))
            .rect();
        assert!(screen.contains_rect(r), "{button} at {r:?} is off screen");
        h.state_mut().confirm = None;
        h.run_steps(2);
    }
}

#[test]
fn test_dialog_reopens_scrolled_to_the_top() {
    use eframe::egui::accesskit::Role;
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size([400.0, 300.0])
        .build_eframe(|cc| App::new(cc, Vec::new(), None));
    h.state_mut().settings.ui_language = crate::core::settings::UiLanguage::ZhTw;
    h.run_steps(3);
    let first_row = |h: &Harness<'static, App>| {
        h.query_by(|n| n.role() == Role::Switch && n.label().as_deref() == Some("列印語法色彩"))
            .map(|n| n.rect())
    };
    h.state_mut().pending.push(C::PageSetup);
    h.run_steps(4);
    let top = first_row(&h).expect("first row visible on opening");
    h.event(Event::PointerMoved(top.center()));
    h.event(Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -400.0),
        modifiers: Modifiers::NONE,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
    });
    h.run_steps(4);
    assert!(
        first_row(&h).is_none_or(|r| r.top() < top.top() - 50.0),
        "the wheel did not scroll the dialog"
    );
    // 標題列右上也有一顆「關閉」，對話框內的按鈕要在對話框視窗裡找。
    dialog(&h)
        .get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some("關閉"))
        .click();
    h.run_steps(3);
    assert!(h.state_mut().dialog.is_none());
    h.state_mut().pending.push(C::PageSetup);
    h.run_steps(4);
    let again = first_row(&h).expect("first row visible after reopening");
    assert!(
        (again.top() - top.top()).abs() < 1.0,
        "reopened at {again:?}, first opened at {top:?}"
    );
}

#[test]
fn test_window_list_close_buttons_are_named_for_screen_readers() {
    let mut h = harness();
    h.state_mut().pending.push(C::New);
    h.run_steps(2);
    assert_eq!(h.state_mut().tabs.len(), 2);
    let names: Vec<String> = h
        .state_mut()
        .tabs
        .iter()
        .map(|t| format!("關閉 {}", t.doc.display_name()))
        .collect();
    h.state_mut().pending.push(C::WindowList);
    h.run_steps(3);
    for name in &names {
        // One in the tab bar and one in the list below it.
        assert_eq!(
            h.query_all_by(|n| n.role() == egui::accesskit::Role::Button
                && n.label().as_deref() == Some(name.as_str()))
                .count(),
            2,
            "{name}"
        );
    }
    let mut pair: Vec<_> = h
        .query_all_by(|n| {
            n.role() == egui::accesskit::Role::Button
                && n.label().as_deref() == Some(names[1].as_str())
        })
        .collect();
    pair.sort_by(|a, b| a.rect().top().total_cmp(&b.rect().top()));
    assert!(
        pair[1].rect().top() > pair[0].rect().bottom(),
        "the list's button sits below the tab bar's"
    );
    pair[1].click();
    h.run_steps(3);
    assert_eq!(h.state_mut().tabs.len(), 1);
    assert_eq!(
        format!("關閉 {}", h.state_mut().tabs[0].doc.display_name()),
        names[0]
    );
}

#[test]
fn test_tab_close_buttons_are_named_for_screen_readers() {
    let mut h = harness();
    h.state_mut().pending.push(C::New);
    h.run_steps(2);
    let names: Vec<String> = h
        .state_mut()
        .tabs
        .iter()
        .map(|t| format!("關閉 {}", t.doc.display_name()))
        .collect();
    assert_eq!(names.len(), 2);
    for name in &names {
        assert_eq!(
            h.query_all_by(|n| n.role() == egui::accesskit::Role::Button
                && n.label().as_deref() == Some(name.as_str()))
                .count(),
            1,
            "{name}"
        );
    }
    h.get_by(|n| {
        n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some(names[0].as_str())
    })
    .click();
    h.run_steps(3);
    assert_eq!(h.state_mut().tabs.len(), 1);
}

#[test]
fn test_preview_tab_close_button_is_named_and_closes_only_the_preview() {
    use super::mdpreview::Placement;
    let mut h = harness();
    h.state_mut().doc_mut().syntax = "Markdown".into();
    h.state_mut().doc_mut().editor.set_text("# Title\n");
    h.state_mut().doc_mut().version += 1;
    let original = h.state_mut().doc_mut().text();
    h.state_mut().pending.push(C::PreviewAuto);
    h.run_steps(3);
    h.state_mut()
        .tab_mut()
        .md_preview
        .as_mut()
        .unwrap()
        .set_placement(Placement::Tab);
    h.run_steps(3);
    let name = format!("關閉預覽 {}", h.state_mut().doc_mut().display_name());
    h.get_by(|n| {
        n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some(name.as_str())
    })
    .click();
    h.run_steps(3);
    let app = h.state_mut();
    assert!(app.tab_mut().md_preview.is_none());
    assert_eq!(app.tabs.len(), 1, "the document stays open");
    assert_eq!(app.doc_mut().text(), original);
}

/// Where the buttons a screen reader would announce as nothing or as symbols only ("×", "−")
/// are. Glyphs that include a letter, such as "A+", are not caught; check those by name.
fn unnamed_buttons(h: &Harness<'static, App>) -> Vec<String> {
    h.query_all_by(|n| {
        n.role() == egui::accesskit::Role::Button
            && n.label()
                .is_none_or(|l| !l.chars().any(char::is_alphanumeric))
    })
    .map(|n| format!("{:?}", n.rect()))
    .collect()
}

#[test]
fn test_icon_buttons_are_named_for_screen_readers() {
    use super::mdpreview::Placement;
    let mut h = harness();
    h.state_mut().doc_mut().syntax = "Markdown".into();
    h.state_mut().pending.push(C::PreviewAuto);
    h.run_steps(3);
    h.state_mut()
        .tab_mut()
        .md_preview
        .as_mut()
        .unwrap()
        .set_placement(Placement::Right);
    h.state_mut().pending.push(C::Find);
    h.run_steps(3);
    h.state_mut().fif.show_results = true;
    h.run_steps(3);
    // Toolbar icons, the find bar, the docked preview toolbar and the Find in Files results.
    let find = super::commands::plain_label(&h.state_mut().cmd_text(C::Find));
    assert!(
        h.query_all_by(|n| n.role() == egui::accesskit::Role::Button
            && n.label().as_deref() == Some(find.as_str()))
            .count()
            >= 1,
        "toolbar icon {find}"
    );
    for zoom in ["縮小字型", "放大字型"] {
        assert_eq!(
            h.query_all_by(
                |n| n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some(zoom)
            )
            .count(),
            1,
            "{zoom}"
        );
    }
    assert!(
        h.query_all_by(|n| n.role() == egui::accesskit::Role::Button
            && n.label().is_some_and(|l| l == "A−" || l == "A+"))
            .next()
            .is_none()
    );
    assert_eq!(unnamed_buttons(&h), Vec::<String>::new());
    h.state_mut().find.visible = false;
    h.state_mut().pending.push(C::GoToLine);
    h.run_steps(3);
    assert_eq!(unnamed_buttons(&h), Vec::<String>::new(), "go-to bar");
    h.state_mut().goto.visible = false;
    h.run_steps(2);

    // Options: a shortcut's remove button on the Keys page and a word's on the spelling page.
    h.state_mut().settings.personal_dictionary = vec!["madedit".into()];
    let save = super::commands::plain_label(&h.state_mut().cmd_text(C::Save));
    h.state_mut().pending.push(C::Options);
    h.run_steps(3);
    h.key_press(egui::Key::F1);
    h.run_steps(3);
    dialog(&h)
        .get_by(|n| {
            n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some(save.as_str())
        })
        .click();
    h.run_steps(3);
    assert!(
        h.query_all_by(|n| n.role() == egui::accesskit::Role::Button
            && n.label().is_some_and(|l| l.starts_with("移除 ")))
            .count()
            >= 1,
        "remove {save}'s shortcut"
    );
    assert_eq!(unnamed_buttons(&h), Vec::<String>::new(), "Keys page");
    h.get_by(|n| {
        n.role() == egui::accesskit::Role::Tab && n.label().as_deref() == Some("拼字檢查")
    })
    .click();
    h.run_steps(3);
    h.get_by(|n| {
        n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("移除 madedit")
    })
    .click();
    h.run_steps(3);
    assert_eq!(unnamed_buttons(&h), Vec::<String>::new(), "spelling page");

    // Find in Files: the button that picks the folder.
    h.state_mut().dialog = None;
    h.state_mut().pending.push(C::FindInFiles);
    h.run_steps(3);
    assert_eq!(
        dialog(&h)
            .query_all_by(|n| n.role() == egui::accesskit::Role::Button
                && n.label().as_deref() == Some("選擇資料夾"))
            .count(),
        1
    );
    assert_eq!(unnamed_buttons(&h), Vec::<String>::new(), "Find in Files");
}

#[test]
fn test_print_preview_toolbar_is_translated_and_named() {
    use crate::core::settings::UiLanguage;
    let mut h = harness();
    h.state_mut().doc_mut().editor.set_text("one\ntwo\n");
    h.state_mut().doc_mut().version += 1;
    h.state_mut().pending.push(C::PrintPreview);
    h.run_steps(4);
    assert!(h.state_mut().preview.is_some());
    let button = |h: &Harness<'static, App>, label: &str| {
        h.query_all_by(|n| {
            n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some(label)
        })
        .count()
    };
    // The first / last page buttons are named instead of read as "⏮" / "⏭".
    assert_eq!(button(&h, "第一頁"), 1);
    assert_eq!(button(&h, "最後一頁"), 1);
    assert!(h.query_by_label("第 1 / 1 頁").is_some());
    assert_eq!(unnamed_buttons(&h), Vec::<String>::new());
    // Print is the window's primary action, filled with the accent like a dialog's OK.
    let print = h
        .get_by(|n| {
            n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("列印...")
        })
        .rect();
    let mut shapes: Vec<&egui::Shape> = h.output().shapes.iter().map(|c| &c.shape).collect();
    let mut filled = false;
    while let Some(shape) = shapes.pop() {
        match shape {
            egui::Shape::Vec(v) => shapes.extend(v.iter()),
            egui::Shape::Rect(r) => {
                filled |=
                    r.fill == crate::app::form::ACCENT && r.rect.contains_rect(print.shrink(1.0))
            }
            _ => {}
        }
    }
    assert!(filled, "Print button {print:?} is not a primary button");
    // Labels drop their colon, like the rest of the interface.
    assert!(h.query_by_label("縮放").is_some());
    // Every toolbar text follows the UI language.
    h.state_mut().settings.ui_language = UiLanguage::En;
    h.run_steps(3);
    for label in [
        "Print...",
        "First page",
        "◀ Previous",
        "Next ▶",
        "Last page",
    ] {
        assert_eq!(button(&h, label), 1, "{label}");
    }
    assert!(button(&h, "Close") >= 1);
    assert!(h.query_by_label("Page 1 of 1").is_some());
    assert!(h.query_by_label("Zoom").is_some());
    for zh in [
        "列印...",
        "第一頁",
        "上一頁",
        "下一頁",
        "最後一頁",
        "第 1 / 1 頁",
        "縮放",
        "關閉",
    ] {
        assert!(
            h.query_all_by(|n| n.label().is_some_and(|l| l.contains(zh))
                || n.value().is_some_and(|v| v.contains(zh)))
                .next()
                .is_none(),
            "{zh} left untranslated"
        );
    }
}

/// A temporary folder removed when dropped, so a failing test does not leave it behind.
struct TempDir(std::path::PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Recent Files open with two existing files, alpha.txt then beta.txt.
fn recent_files_fixture(name: &str) -> (TempDir, Harness<'static, App>, std::path::PathBuf) {
    let dir = TempDir(std::env::temp_dir().join(format!("madedit-{name}-{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let (a, b) = (dir.0.join("alpha.txt"), dir.0.join("beta.txt"));
    std::fs::write(&a, "alpha").unwrap();
    std::fs::write(&b, "beta").unwrap();
    let mut h = harness();
    h.state_mut().settings.recent_files = vec![a, b.clone()];
    h.state_mut().pending.push(C::RecentFilesList);
    h.run_steps(3);
    (dir, h, b)
}

/// The active document's file name; compared by name because the temporary folder can be a
/// symlink (/var → /private/var on macOS).
fn open_file_name(h: &mut Harness<'static, App>) -> Option<std::ffi::OsString> {
    h.state_mut()
        .doc()
        .path
        .as_ref()
        .and_then(|p| p.file_name())
        .map(|n| n.to_os_string())
}

#[test]
fn test_recent_files_enter_opens_the_first_match_from_the_filter() {
    let (_dir, mut h, beta) = recent_files_fixture("recent");
    type_text(&mut h, "beta");
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(open_file_name(&mut h).as_deref(), beta.file_name());
    assert!(h.state_mut().dialog.is_none());
}

#[test]
fn test_recent_files_enter_on_a_row_opens_that_row() {
    let (_dir, mut h, beta) = recent_files_fixture("recent-row");
    // From the filter, Tab reaches the first row and then the second.
    for _ in 0..2 {
        h.key_press(Key::Tab);
        h.run_steps(2);
    }
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(open_file_name(&mut h).as_deref(), beta.file_name());
}

#[test]
fn test_enter_on_a_missing_recent_file_asks_to_create_it() {
    let mut h = harness();
    h.state_mut().settings.recent_files = vec![std::path::PathBuf::from(
        "/nonexistent-madedit-dir/missing.txt",
    )];
    h.state_mut().pending.push(C::RecentFilesList);
    h.run_steps(3);
    type_text(&mut h, "missing");
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert!(
        matches!(h.state_mut().confirm, Some(Confirm::CreateNew { .. })),
        "the same Enter must not dismiss the prompt"
    );
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(h.state_mut().confirm.is_none());
}

#[test]
fn test_message_ignores_the_key_pressed_in_the_frame_it_opens() {
    let mut h = harness();
    // The Enter that led to an error (opening a file, say) arrives in the message's first frame.
    h.state_mut().confirm = Some(Confirm::Message {
        title: "t".into(),
        text: "x".into(),
    });
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert!(
        h.state_mut().confirm.is_some(),
        "dismissed before it was drawn"
    );
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert!(h.state_mut().confirm.is_none());
}

#[test]
fn test_dialog_handed_over_counts_as_opened() {
    let mut h = harness();
    h.state_mut().pending.push(C::About);
    h.run_steps(3);
    let about = h.state_mut().dialog.as_ref().map(std::mem::discriminant);
    h.get_by(|n| {
        n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("鍵盤快捷鍵")
    })
    .click();
    // Frame by frame up to the hand-over: the frame that made it drew About, which is what
    // must be recorded, so Shortcuts counts as opened on its first frame.
    for _ in 0..5 {
        h.run_steps(1);
        if matches!(h.state_mut().dialog, Some(Dialog::Shortcuts { .. })) {
            break;
        }
    }
    assert!(matches!(
        h.state_mut().dialog,
        Some(Dialog::Shortcuts { .. })
    ));
    assert_eq!(h.state_mut().shown_dialog, about);
    h.run_steps(1);
    let app = h.state_mut();
    assert_eq!(
        app.shown_dialog,
        app.dialog.as_ref().map(std::mem::discriminant)
    );
}

#[test]
fn test_recent_files_filter_takes_focus_after_another_dialog_replaced_it() {
    let mut h = harness();
    h.state_mut().settings.recent_files = vec![std::path::PathBuf::from("/tmp/x-alpha.txt")];
    h.state_mut().pending.push(C::RecentFilesList);
    h.run_steps(3);
    h.state_mut().pending.push(C::WordCount);
    h.run_steps(3);
    h.state_mut().dialog = None;
    h.run_steps(2);
    h.state_mut().pending.push(C::RecentFilesList);
    h.run_steps(3);
    type_text(&mut h, "zzz");
    assert!(
        matches!(&h.state_mut().dialog, Some(Dialog::RecentFiles { filter }) if filter == "zzz")
    );
}
/// 含全形字的超長行水平捲動：視窗起點的位元組格線會落在多位元組字元中間，不得 panic
#[test]
fn test_cjk_long_line_horizontal_scroll() {
    let mut h = harness();
    // 一長串全形字（字串）：視窗起點會落在多位元組字元中間
    let line = format!("let s = \"{}\";", "中文內容測試".repeat(4_000));
    {
        let doc = h.state_mut().doc_mut();
        doc.syntax = "Rust".into();
        doc.syntax_cache.clear();
    }
    h.event(Event::Paste(line.clone()));
    h.run_steps(3);
    let chars = h.state().doc().editor.line_char_count(0);
    assert_eq!(chars, line.chars().count());
    // 逐段把游標移到行內各處：畫面捲動會推進可見視窗，沿途每個視窗都要能切片與解析
    for step in 0..=32 {
        let col = chars * step / 32;
        h.state_mut().doc_mut().editor.set_caret(0, col);
        h.state_mut().tab_mut().view.ensure_visible = true;
        h.run_steps(1);
        assert_eq!(h.state().doc().editor.selection.head.col, col);
    }
    // 回到行首：視窗反向移動也不得 panic
    h.state_mut().doc_mut().editor.set_caret(0, 0);
    h.state_mut().tab_mut().view.ensure_visible = true;
    h.run_steps(2);
    assert_eq!(
        h.state().doc().editor.lines.len(),
        1,
        "水平捲動不會產生新行"
    );
}

/// 滑鼠拖曳選取：選取範圍必須從按下的位置開始，往回拖曳時第一個字元不得被跳過
#[test]
fn test_mouse_drag_selects_from_press_position() {
    use eframe::egui;
    let mut h = harness();
    h.state_mut().settings.fixed_width = true;
    type_text(&mut h, "abcdefghij");
    h.run_steps(2);
    let (rect, cell_w) = {
        let s = h.state_mut();
        let rect = s.tab_mut().view.text_rect;
        (rect, s.widths.cell_w)
    };
    let y = rect.top() + 4.0;
    let x = |col: f32| rect.left() + col * cell_w;

    // 往後拖曳：按在 col 2，拖到 col 5，應選到 "cde"
    h.drag_at(egui::pos2(x(2.0), y));
    h.run_steps(1);
    h.hover_at(egui::pos2(x(3.0), y));
    h.run_steps(1);
    h.hover_at(egui::pos2(x(5.0), y));
    h.run_steps(1);
    h.drop_at(egui::pos2(x(5.0), y));
    h.run_steps(1);
    assert_eq!(
        h.state().doc().editor.selected_text(),
        "cde",
        "往後拖曳的選取範圍"
    );

    // 往前（往回）拖曳：按在 col 5，拖到 col 2，應選到 "cde"
    h.drag_at(egui::pos2(x(5.0), y));
    h.run_steps(1);
    h.hover_at(egui::pos2(x(4.0), y));
    h.run_steps(1);
    h.hover_at(egui::pos2(x(2.0), y));
    h.run_steps(1);
    h.drop_at(egui::pos2(x(2.0), y));
    h.run_steps(1);
    assert_eq!(
        h.state().doc().editor.selected_text(),
        "cde",
        "往前拖曳的選取範圍"
    );

    // 手快速甩動：一次就超過臨界距離，起點仍要是按下的位置
    h.drag_at(egui::pos2(x(1.0), y));
    h.run_steps(1);
    h.hover_at(egui::pos2(x(8.0), y));
    h.run_steps(1);
    h.drop_at(egui::pos2(x(8.0), y));
    h.run_steps(1);
    assert_eq!(
        h.state().doc().editor.selected_text(),
        "bcdefgh",
        "快速拖曳的選取範圍"
    );
}

/// 滑鼠跨行往回拖曳：起點的行與欄都要是按下的位置
#[test]
fn test_mouse_backward_drag_across_lines() {
    use eframe::egui;
    let mut h = harness();
    h.state_mut().settings.fixed_width = true;
    type_text(&mut h, "abcdefghij");
    h.key_press(Key::Enter);
    h.run_steps(1);
    type_text(&mut h, "klmnopqrst");
    h.run_steps(2);
    let (rect, cell_w, row_h) = {
        let s = h.state_mut();
        let rect = s.tab_mut().view.text_rect;
        let row_h = (s.widths.text_h * s.settings.line_spacing.clamp(100, 250) as f32 / 100.0)
            .round()
            .max(1.0);
        (rect, s.widths.cell_w, row_h)
    };
    let y = |row: f32| rect.top() + row * row_h + 4.0;
    let x = |col: f32| rect.left() + col * cell_w;

    // 按在第二行 col 3，往回拖到第一行 col 1，應選到第一行 col 1 起至第二行 col 3
    h.drag_at(egui::pos2(x(3.0), y(1.0)));
    h.run_steps(1);
    h.hover_at(egui::pos2(x(2.0), y(1.0)));
    h.run_steps(1);
    h.hover_at(egui::pos2(x(1.0), y(0.0)));
    h.run_steps(1);
    h.drop_at(egui::pos2(x(1.0), y(0.0)));
    h.run_steps(1);
    assert_eq!(
        h.state().doc().editor.selected_text(),
        "bcdefghij\nklm",
        "跨行往回拖曳的選取範圍"
    );
}

/// 有結果時按下「清除」：同一幀仍在繪製舊結果，動作必須延後到繪製結束，不能越界
#[test]
fn test_find_in_files_clear_survives_the_same_frame_drawing() {
    use egui::accesskit::Role;
    let dir = std::env::temp_dir().join(format!("madedit_ui_fif_clear_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("clear.txt");
    std::fs::write(&file, "needle one\nplain\nneedle two\n").unwrap();
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size([1000.0, 700.0])
        .build_eframe(|cc| {
            App::with_settings(cc, vec![file.clone()], None, quiet_settings(), None)
        });
    h.state_mut().settings.find_in_files.opened_files_only = true;
    h.run_steps(3);
    h.state_mut().start_find_in_files("needle".into(), None);
    for _ in 0..200 {
        h.run_steps(1);
        if !h.state_mut().fif.running {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    h.run_steps(2);
    assert_eq!(h.state_mut().fif.results.len(), 2);
    h.get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some("清除"))
        .click();
    h.run_steps(2);
    let s = h.state_mut();
    assert!(s.fif.results.is_empty(), "results must be cleared");
    assert!(s.fif.notes.is_empty());
    assert_eq!(s.fif.replaced, 0);
    assert_eq!(s.fif.status, super::findfiles::Status::Idle);
    // 清除後可以再次搜尋
    h.state_mut().start_find_in_files("two".into(), None);
    for _ in 0..200 {
        h.run_steps(1);
        if !h.state_mut().fif.running {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    h.run_steps(2);
    assert_eq!(h.state_mut().fif.results.len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 第 150 欄的符合：片段以符合處為中心，列上找得到、點擊後仍選取原始欄位
#[test]
fn test_find_in_files_row_shows_and_opens_matches_beyond_the_excerpt_budget() {
    use egui::accesskit::Role;
    let dir = std::env::temp_dir().join(format!("madedit_ui_fif_deep_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("deep.txt"),
        format!("{}needle tail\n", "x".repeat(150)),
    )
    .unwrap();

    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size([1000.0, 700.0])
        .build_eframe(|cc| App::new(cc, vec![], None));
    h.run_steps(3);
    {
        let opts = &mut h.state_mut().settings.find_in_files;
        opts.directory = dir.to_string_lossy().into_owned();
        opts.opened_files_only = false;
        opts.file_filter = "*.txt".into();
        opts.exclude_filter.clear();
    }
    h.state_mut().start_find_in_files("needle".into(), None);
    for _ in 0..200 {
        h.run_steps(1);
        if !h.state_mut().fif.running {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    h.run_steps(2);
    assert_eq!(h.state_mut().fif.results.len(), 1);
    // 片段不是行首前 100 字：名稱含符合前 24 字與符合字串本身（繪製時才加「…」）
    let row = format!("1: {}needle tail", "x".repeat(24));
    assert!(
        h.query_all_by(|n| n.role() == Role::Button && n.label().as_deref() == Some(row.as_str()))
            .count()
            > 0,
        "missing deep-match row {row}"
    );
    h.get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some(row.as_str()))
        .click();
    h.run_steps(3);
    assert_eq!(
        h.state_mut().doc().editor.selected_text(),
        "needle",
        "點擊結果應選取原始欄位的符合文字"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 查詢與文件不變時，移動游標或 Find Next 不得重啟全文計數，只更新目前序號
#[test]
fn test_find_bar_navigation_does_not_restart_the_full_text_count() {
    let mut h = harness();
    {
        let s = h.state_mut();
        (
            s.settings.search_match_case,
            s.settings.search_whole_word,
            s.settings.search_regex,
        ) = (false, false, false);
        s.doc_mut().editor.set_text("one two one\nONE");
        s.doc_mut().version += 1;
        s.pending.push(C::Find);
    }
    h.run_steps(3);
    type_text(&mut h, "one");
    h.run_steps(2);
    assert!(h.query_by_label("共 3 個符合").is_some());
    let key = h.state_mut().find.live.counts_key;
    let pattern = h.state_mut().find.live.pattern_id;
    // Find Next（F3）只移動目前序號
    h.state_mut().pending.push(C::FindNext);
    h.run_steps(3);
    assert_eq!(
        h.state_mut().find.live.counts_key,
        key,
        "navigation must not restart the full-text count"
    );
    assert_eq!(h.state_mut().find.live.pattern_id, pattern);
    assert!(h.query_by_label("1 / 3").is_some());
    // 一般游標移動也一樣
    h.state_mut().doc_mut().editor.set_caret(1, 1);
    h.run_steps(2);
    assert_eq!(h.state_mut().find.live.counts_key, key);
    assert!(h.query_by_label("共 3 個符合").is_some());
    // 編輯文件才重新計數
    h.state_mut()
        .doc_mut()
        .editor
        .set_text("one two one two one\nONE");
    h.state_mut().doc_mut().version += 1;
    h.run_steps(2);
    assert_ne!(
        h.state_mut().find.live.counts_key,
        key,
        "an edit must recompute the counts"
    );
    assert!(h.query_by_label("共 4 個符合").is_some());
}

/// A pattern that can match a line break is matched on the joined document: Find Next selects
/// across lines, a selection that spans lines still has a rank, and an edit rebuilds the index.
#[test]
fn test_find_window_cross_line_query_navigates_and_ranks() {
    use crate::core::editor::TextPosition;
    let mut h = harness();
    {
        let s = h.state_mut();
        (
            s.settings.search_match_case,
            s.settings.search_whole_word,
            s.settings.search_regex,
        ) = (false, false, true);
        s.doc_mut()
            .editor
            .set_text("foo bar\nbar foo\nfoo bar\nbar end");
        s.doc_mut().version += 1;
        s.find.query = "bar\\nbar".into();
        s.pending.push(C::Find);
    }
    h.run_steps(3);
    assert!(h.query_by_label("共 2 個符合").is_some());
    let selected = |h: &mut Harness<'static, App>| {
        let sel = h.state_mut().doc().editor.selection;
        (sel.start(), sel.end())
    };
    h.state_mut().pending.push(C::FindNext);
    h.run_steps(3);
    assert_eq!(
        selected(&mut h),
        (TextPosition::new(0, 4), TextPosition::new(1, 3))
    );
    assert!(
        h.query_by_label("1 / 2").is_some(),
        "a match across lines still has a rank"
    );
    h.state_mut().pending.push(C::FindNext);
    h.run_steps(3);
    assert_eq!(
        selected(&mut h),
        (TextPosition::new(2, 4), TextPosition::new(3, 3))
    );
    assert!(h.query_by_label("2 / 2").is_some());
    h.state_mut().pending.push(C::FindNext);
    h.run_steps(3);
    assert!(h.query_by_label("1 / 2").is_some(), "wraps to the first");
    // Previous with wrap: from the first match's start back to the last one.
    h.state_mut().pending.push(C::FindPrevious);
    h.run_steps(3);
    assert!(h.query_by_label("2 / 2").is_some());
    // The joined copy follows the document version: an edit recomputes the index.
    h.state_mut()
        .doc_mut()
        .editor
        .set_text("foo bar\nbar foo\nfoo baz\nbar end");
    h.state_mut().doc_mut().version += 1;
    h.run_steps(2);
    assert!(h.query_by_label("共 1 個符合").is_some());
    // Searched literally, the two characters `\n` never leave the line engine.
    {
        let s = h.state_mut();
        s.settings.search_regex = false;
        s.doc_mut().editor.set_text("a\\nb\nplain");
        s.doc_mut().version += 1;
        s.find.query = "\\n".into();
    }
    h.run_steps(2);
    assert!(h.query_by_label("共 1 個符合").is_some());
}

/// The core reports a search failure as a typed error; the window shows it in the interface
/// language, where it used to show the core's Traditional Chinese text in every language.
#[test]
fn test_search_errors_follow_the_interface_language() {
    use crate::core::settings::UiLanguage;
    let mut h = harness();
    h.state_mut().settings.ui_language = UiLanguage::En;
    h.state_mut().settings.search_regex = true;
    h.state_mut().pending.push(C::Find);
    h.run_steps(3);
    h.state_mut().find.query = "(".into();
    h.run_steps(2);
    assert!(h.query_by_label("Invalid regular expression").is_some());
    h.state_mut().find.hex = true;
    h.state_mut().find.query = "ABC".into();
    h.run_steps(2);
    assert!(
        h.query_by_label("The hex pattern must have an even number of digits")
            .is_some()
    );
}

/// The Previous / Next buttons follow the interface language; "Next" used a missing key and
/// stayed in Traditional Chinese.
#[test]
fn test_find_window_buttons_follow_the_interface_language() {
    use crate::core::settings::UiLanguage;
    let mut h = harness();
    h.state_mut().settings.ui_language = UiLanguage::En;
    h.state_mut().pending.push(C::Find);
    h.run_steps(3);
    let button = |h: &Harness<'static, App>, label: &str| {
        h.query_all_by(|n| {
            n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some(label)
        })
        .count()
    };
    assert_eq!(button(&h, "Previous"), 1);
    assert_eq!(button(&h, "Next"), 1);
    assert_eq!(button(&h, "下一個"), 0);
}

/// Ctrl+Enter inserts a line break through the text box itself, so egui moves the caret after
/// it and scrolls the box to keep the caret in view. Inserting the break by hand after the box
/// was drawn left the view where it was, with the caret out of sight.
#[test]
fn test_find_window_ctrl_enter_keeps_the_caret_in_view() {
    use egui::accesskit::Role;
    let mut h = harness();
    h.state_mut().pending.push(C::Find);
    h.run_steps(3);
    // Ten lines in a four-line box; the caret goes to the very end, which scrolls the box.
    h.state_mut().find.query = "a\nb\nc\nd\ne\nf\ng\nh\ni\nj".into();
    h.run_steps(2);
    focus_field(&mut h, 0);
    h.key_press_modifiers(Modifiers::CTRL, Key::End);
    h.run_steps(3);
    // The text node reports the unclipped content, which moves up as the box scrolls down.
    let content_top = |h: &mut Harness<'static, App>| {
        h.query_all_by(|n| n.role() == Role::MultilineTextInput)
            .next()
            .map(|n| n.rect().top())
            .unwrap()
    };
    let at_end = content_top(&mut h);
    h.key_press_modifiers(Modifiers::CTRL, Key::Enter);
    h.run_steps(3);
    assert_eq!(h.state_mut().find.query, "a\nb\nc\nd\ne\nf\ng\nh\ni\nj\n");
    let after = content_top(&mut h);
    assert!(
        after < at_end,
        "the box must follow the caret onto the new line: content top {at_end} -> {after}"
    );
}

/// The wheel steps the find box's caret by whole rows of scrolled distance. egui smooths one
/// notch over several frames, and each frame used to move the caret at least one line, so a
/// small scroll jumped several lines; the empty line after a trailing newline was unreachable.
#[test]
fn test_find_box_wheel_steps_whole_rows_and_reaches_the_last_line() {
    use egui::accesskit::Role;
    let mut h = harness();
    h.state_mut().pending.push(C::Find);
    h.run_steps(3);
    h.state_mut().find.query = "a\nb\nc\n".into();
    h.run_steps(2);
    focus_field(&mut h, 0);
    h.key_press_modifiers(Modifiers::CTRL, Key::Home);
    h.run_steps(2);
    let centre = h
        .query_all_by(|n| n.role() == Role::MultilineTextInput)
        .next()
        .map(|n| n.rect().center())
        .unwrap();
    h.event(Event::PointerMoved(egui::pos2(
        centre.x as f32,
        centre.y as f32,
    )));
    let wheel = |h: &mut Harness<'static, App>, dy: f32| {
        h.event(Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, dy),
            modifiers: Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        });
        h.run_steps(20);
    };
    // Less than one row: the caret stays on the first line.
    wheel(&mut h, -4.0);
    h.event(Event::Text("X".into()));
    h.run_steps(2);
    assert_eq!(h.state_mut().find.query, "Xa\nb\nc\n");
    // Far past the end: the caret stops on the empty last line.
    wheel(&mut h, -2000.0);
    h.event(Event::Text("Y".into()));
    h.run_steps(2);
    assert_eq!(h.state_mut().find.query, "Xa\nb\nc\nY");
}

/// The status bar keeps one row and the window's width, whatever the message. One built from
/// a multi-line search query shows the query on a single line, and a long message is cut with
/// an ellipsis instead of growing the bar (the whole text is its tooltip).
#[test]
fn test_status_bar_keeps_one_row_and_the_window_width() {
    use egui::accesskit::Role;
    let mut h = harness();
    type_text(&mut h, "plain text");
    h.state_mut().pending.push(C::Find);
    h.run_steps(3);
    {
        // The box requests focus itself: clicking it would aim at the centre of its unclipped
        // content, which for sixteen lines lies below the visible rows.
        let s = h.state_mut();
        s.find.query = "a\nb\nc\nd\ne\nf\ng\nh\ni\nj\nk\nl\nm\nn\no\np".into();
        s.find.focus = true;
    }
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.run_steps(3);
    let status = h
        .state_mut()
        .status
        .clone()
        .expect("not found is reported in the status bar")
        .0;
    assert!(
        !status.contains(['\n', '\r']),
        "the status message must be one line: {status:?}"
    );
    assert!(
        status.contains('\\'),
        "line breaks are written as \\n: {status:?}"
    );
    let bar = h
        .query_all_by(|n| {
            n.role() == Role::Label && n.value().is_some_and(|v| v.starts_with("找不到「a"))
        })
        .next()
        .expect("the status label");
    assert!(
        bar.rect().height() < 24.0,
        "a query of sixteen lines must not heighten the bar: {:?}",
        bar.rect()
    );
    let long = format!("找不到{}", "x".repeat(500));
    h.state_mut().set_status(long.clone());
    h.run_steps(2);
    let bar = h
        .query_all_by(|n| n.role() == Role::Label && n.value().is_some_and(|v| v == long))
        .next()
        .expect("the status label");
    let (r, screen) = (bar.rect(), h.ctx.content_rect());
    assert!(
        r.height() < 24.0,
        "the status message must stay on one row: {r:?}"
    );
    assert!(
        r.left() >= screen.left() && r.right() <= screen.right() + 0.5,
        "the status message must stay inside the window: {r:?} vs {screen:?}"
    );
}

/// The find box paints a caret as tall as its row and no taller. The edit's own caret is the
/// row plus 1.5 points above and below, two points wide, which at this text size reads as a
/// heavy bar. Needs a GPU adapter: `cargo test --locked caret_is_as_tall -- --ignored`.
#[test]
#[ignore = "needs a wgpu adapter"]
fn test_find_box_caret_is_as_tall_as_its_row() {
    use egui::accesskit::Role;
    use egui_kittest::kittest::Queryable;
    let mut h = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_pixels_per_point(1.0)
        .with_size([460.0, 420.0])
        .wgpu()
        .build_eframe(|cc| App::with_settings(cc, Vec::new(), None, quiet_settings(), None));
    h.state_mut().settings.ui_language = crate::core::settings::UiLanguage::ZhTw;
    let caret = h.ctx.global_style().visuals.text_cursor.stroke.color;
    h.state_mut().pending.push(C::Find);
    h.run_steps(4);
    // A steady caret, so that a blink cannot hide it from the pixels (set after the app's own style).
    h.ctx
        .all_styles_mut(|s| s.visuals.text_cursor.blink = false);
    h.state_mut().find.query = "a".into();
    h.state_mut().find.focus = true;
    h.run_steps(4);
    // The node reports the text rectangle: four rows of the box, the first starting at its top.
    let field = h
        .query_all_by(|n| n.role() == Role::MultilineTextInput)
        .next()
        .expect("the search box")
        .rect();
    let row_h = field.height() / 4.0;
    let img = h.render().expect("draw");
    // The box's background, sampled well away from the text and the caret. A pixel "lit" is
    // more than half-way from that background to the caret's colour; the thin antialiased
    // caret never reaches the full colour, so an exact match would miss it.
    let bg = *img.get_pixel(field.right() as u32 - 2, field.top() as u32 + 2);
    let dist = |a: &image::Rgba<u8>, b: &image::Rgba<u8>| {
        (0..3)
            .map(|i| (a.0[i] as f32 - b.0[i] as f32).powi(2))
            .sum::<f32>()
            .sqrt()
    };
    let half = 0.5 * dist(&bg, &image::Rgba(caret.to_array()));
    // (The focused border, 4 points above and below, is left out of the scan.)
    let scan = field.top() as i32 - 2..field.bottom() as i32 + 2;
    let lit = |x: i32, y: i32| dist(img.get_pixel(x as u32, y as u32), &bg) > half;
    // The caret's column: the one with the most lit rows (more than any letter stem).
    let column = (field.left() as i32..field.right() as i32)
        .max_by_key(|x| scan.clone().filter(|y| lit(*x, *y)).count())
        .expect("a caret on screen");
    let solid = scan.filter(|y| lit(column, *y)).collect::<Vec<i32>>();
    let (count, last) = (
        solid.len() as f32,
        *solid.last().expect("a caret on screen"),
    );
    assert!(
        count >= row_h - 2.5,
        "a caret must be on screen: without it the widest letter stem would be measured instead ({count} rows {solid:?})"
    );
    assert!(
        count <= row_h + 1.5,
        "the caret must be no taller than its row {row_h}: {count} rows {solid:?}"
    );
    assert!(
        last as f32 <= field.top() + row_h,
        "the caret must not reach below its row: last row {last}, row ends {}",
        field.top() + row_h
    );
}

/// 文件視圖的「列表」頁籤列出收藏根節點、群組與檔案；加入目前檔案時自動建立預設群組，
/// 且同一檔案不重複。
#[test]
fn test_file_view_lists_groups_and_adds_the_active_file() {
    let dir = std::env::temp_dir().join(format!("madedit-favorites-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("報價.txt");
    std::fs::write(&file, "one").unwrap();

    let mut h = harness();
    h.state_mut().settings.show_file_view = true;
    h.state_mut().open_path(&file);
    h.state_mut().add_active_to_favorites(None);
    h.run_steps(3);
    {
        let favorites = &h.state().settings.favorites;
        assert_eq!(favorites.len(), 1);
        assert_eq!(favorites[0].name, "常用");
        assert_eq!(favorites[0].items.len(), 1);
        assert_eq!(
            favorites[0].items[0].path.canonicalize().unwrap(),
            file.canonicalize().unwrap()
        );
        assert!(
            favorites[0].expanded,
            "a new group must be open so the added file is visible"
        );
    }
    // 分頁標題和樹狀項目同名，先給項目一個不同的顯示名稱再查詢，才不會同時命中兩個節點。
    h.state_mut()
        .apply_favorite_name(FavTarget::Item(0, 0), "報價單");
    h.run_steps(3);
    assert!(
        h.query_by_label("歷史檔案").is_some(),
        "the file view should show its List tab"
    );
    assert!(
        h.query_by_label("快速開啟").is_some(),
        "the List tab should show the Favorites root node"
    );
    assert!(
        h.query_by_label("常用").is_some(),
        "the group should be listed under the root node"
    );
    assert!(
        h.query_by_label("報價單").is_some(),
        "the item should be listed under its group"
    );

    // 同一個檔案不重複加入，群組數量也不變
    assert_eq!(h.state_mut().add_favorite_paths(None, [file.clone()]), 0);
    assert_eq!(h.state_mut().settings.favorites[0].items.len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 「列表」頁：收藏列與最近清單列尾的 ×（懸停顯示）只移除該條目，不刪除檔案本身。
#[test]
fn test_file_view_list_remove_buttons_clear_favorites_and_recent() {
    let mut h = harness();
    {
        let s = &mut h.state_mut().settings;
        s.show_file_view = true;
        s.favorites_recent_expanded = true;
        let mut group = FavoriteGroup::new("常用");
        group.add(std::env::temp_dir().join("fav-a.txt"));
        s.favorites.push(group);
        s.favorites[0].expanded = true;
        s.recent_files
            .push(std::env::temp_dir().join("recent-a.txt"));
    }
    h.run_steps(3);
    // 收藏列懸停 → 列尾 × 出現 → 點擊只移除收藏條目
    h.get_by(|n| {
        n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("fav-a.txt")
    })
    .hover();
    h.run_steps(3);
    h.get_by(|n| {
        n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("移除此收藏")
    })
    .click();
    h.run_steps(3);
    assert!(
        h.state().settings.favorites[0].items.is_empty(),
        "點擊列尾 × 後收藏條目應被移除"
    );
    // 最近清單同樣處理
    h.get_by(|n| {
        n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("recent-a.txt")
    })
    .hover();
    h.run_steps(3);
    h.get_by(|n| {
        n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("從最近清單移除")
    })
    .click();
    h.run_steps(3);
    assert!(
        h.state().settings.recent_files.is_empty(),
        "點擊列尾 × 後最近條目應被移除"
    );
}

/// 開啟整組收藏時，已不存在的檔案直接略過，不會逐一詢問是否建立新檔。
#[test]
fn test_opening_a_favorite_group_skips_missing_files_without_a_create_prompt() {
    let dir = std::env::temp_dir().join(format!("madedit-favorites-open-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let first = dir.join("first.txt");
    let second = dir.join("second.txt");
    std::fs::write(&first, "first").unwrap();
    std::fs::write(&second, "second").unwrap();

    let mut h = harness();
    {
        let mut group = FavoriteGroup::new("工作");
        group.add(first.clone());
        group.add(dir.join("removed.txt"));
        group.add(second.clone());
        h.state_mut().settings.favorites.push(group);
    }
    h.state_mut().open_favorite_group(0);
    h.run_steps(3);
    assert!(
        h.state_mut().confirm.is_none(),
        "a missing favorite must not ask to create a file"
    );
    let open_paths: Vec<_> = h
        .state()
        .tabs
        .iter()
        .filter_map(|tab| tab.doc.path.clone())
        .collect();
    assert!(open_paths.contains(&first.canonicalize().unwrap()));
    assert!(open_paths.contains(&second.canonicalize().unwrap()));
    assert_eq!(open_paths.len(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 在「收藏」根節點按右鍵，可用選單一次把所有開啟的檔案加入同一個群組。
#[test]
fn test_file_view_root_context_menu_adds_all_open_files() {
    let dir = std::env::temp_dir().join(format!("madedit-file-view-menu-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let first = dir.join("one.txt");
    let second = dir.join("two.txt");
    std::fs::write(&first, "one").unwrap();
    std::fs::write(&second, "two").unwrap();

    let mut h = harness();
    h.state_mut().settings.show_file_view = true;
    h.state_mut().open_path(&first);
    h.state_mut().open_path(&second);
    h.run_steps(3);
    h.get_by(|n| {
        n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("快速開啟")
    })
    .click_secondary();
    h.run_steps(3);
    h.get_by(|n| n.label().is_some_and(|l| l.contains("新增所有開啟的檔案")))
        .click();
    h.run_steps(3);
    {
        let favorites = &h.state().settings.favorites;
        assert_eq!(favorites.len(), 1, "adding from the root creates one group");
        assert_eq!(favorites[0].name, "常用");
        assert_eq!(
            favorites[0].items.len(),
            2,
            "both open files should be added"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// 以合成事件驅動面板拖動：按下來源行 → 移動到目標行下半 → 放開。
fn drag_row(h: &mut Harness<'static, App>, source: &str, target: &str) {
    let src = h
        .get_by(|n| {
            n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some(source)
        })
        .rect();
    let dst = h
        .get_by(|n| {
            n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some(target)
        })
        .rect();
    h.event(Event::PointerButton {
        pos: src.center(),
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(2);
    // 目標行下半沿：插入點 = 目標行索引 + 1（跨過中線才換位）
    h.event(Event::PointerMoved(dst.center() + egui::vec2(0.0, 6.0)));
    h.run_steps(2);
    h.event(Event::PointerButton {
        pos: dst.center() + egui::vec2(0.0, 6.0),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(3);
}

/// 樹控件分區語義：展開／收起只認行首箭頭區；行主體單擊只選中，雙擊只批量開啟（不閃展開）。
#[test]
fn test_file_view_group_row_arrow_zone_toggles_and_double_click_only_opens() {
    use crate::app::favorites::GROUP_INDENT;
    let dir = std::env::temp_dir().join(format!("madedit-fav-mouse-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("m1.txt");
    std::fs::write(&file, "one").unwrap();

    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_pixels_per_point(1.0)
        // 雙擊判定有時間窗，必須與 tab 標題雙擊測試同一節奏（每幀 50ms）
        .with_step_dt(0.05)
        .with_size([1000.0, 700.0])
        .build_eframe(|cc| App::with_settings(cc, Vec::new(), None, quiet_settings(), None));
    h.state_mut().settings.ui_language = crate::core::settings::UiLanguage::ZhTw;
    {
        let s = &mut h.state_mut().settings;
        s.show_file_view = true;
        let mut group = FavoriteGroup::new("常用");
        group.add(file.clone());
        group.expanded = true;
        s.favorites.push(group);
    }
    h.run_steps(3);
    let base_tabs = h.state().tabs.len(); // harness 啟動自帶一個「未命名」分頁，以差值判斷開檔
    let row = |h: &Harness<'static, App>| {
        h.get_by(|n| {
            n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("常用")
        })
        .rect()
    };
    // 行主體單擊：慣性（MTT 同款），不得選中也不得切換展開。
    let rect = row(&h);
    h.event(Event::PointerButton {
        pos: rect.center(),
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(1);
    h.event(Event::PointerButton {
        pos: rect.center(),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(2);
    assert_eq!(h.state().fav_selected, None, "行主體單擊應為慣性");
    assert!(
        h.state().settings.favorites[0].expanded,
        "行主體單擊不得收起群組"
    );
    // 箭頭區單擊：收起。
    let rect = row(&h);
    let arrow_at = egui::pos2(rect.left() + GROUP_INDENT + 9.0, rect.center().y);
    h.event(Event::PointerButton {
        pos: arrow_at,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(1);
    h.event(Event::PointerButton {
        pos: arrow_at,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(2);
    assert!(
        !h.state().settings.favorites[0].expanded,
        "箭頭區單擊應收起群組"
    );
    assert_eq!(
        h.state().tabs.len(),
        base_tabs,
        "收起操作不得開啟檔案（tabs={:?}）",
        h.state()
            .tabs
            .iter()
            .map(|t| t.doc.display_name())
            .collect::<Vec<_>>()
    );
    // 箭頭區再單擊：重新展開（條目可見後才好雙擊）。
    let rect = row(&h);
    let arrow_at = egui::pos2(rect.left() + GROUP_INDENT + 9.0, rect.center().y);
    h.event(Event::PointerButton {
        pos: arrow_at,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(1);
    h.event(Event::PointerButton {
        pos: arrow_at,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(2);
    assert!(
        h.state().settings.favorites[0].expanded,
        "箭頭區單擊應重新展開群組"
    );
    // 等雙擊時間窗（0.3s）過期，也讓前面的箭頭擊點遠離雙擊點，避免干擾 egui 的連擊計數。
    h.run_steps(8);
    // 行主體雙擊：僅批量開啟，展開狀態不變（不閃）。與 tab 標題雙擊測試同節奏：press+release 同幀。
    let rect = row(&h);
    for _ in 0..2 {
        for pressed in [true, false] {
            h.event(Event::PointerButton {
                pos: rect.center(),
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
        h.run_steps(1);
    }
    h.run_steps(3);
    assert!(
        h.state().settings.favorites[0].expanded,
        "雙擊不得改變展開狀態"
    );
    // 「取代目前開啟的分頁」：整組開啟會關掉既有分頁，只看最終開了群組內的檔案。
    assert_eq!(
        h.state()
            .tabs
            .iter()
            .map(|t| t.doc.display_name())
            .collect::<Vec<_>>(),
        vec!["m1.txt"],
        "雙擊應批量開啟群組內檔案"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 最近清單列雙擊：第二擊跳過，檔案只開一次（不重複 open_path）。
#[test]
fn test_file_view_recent_row_double_click_opens_once() {
    let dir = std::env::temp_dir().join(format!("madedit-fav-recent-dbl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("r1.txt");
    std::fs::write(&file, "one").unwrap();

    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_pixels_per_point(1.0)
        .with_step_dt(0.05)
        .with_size([1000.0, 700.0])
        .build_eframe(|cc| App::with_settings(cc, Vec::new(), None, quiet_settings(), None));
    h.state_mut().settings.ui_language = crate::core::settings::UiLanguage::ZhTw;
    {
        let s = &mut h.state_mut().settings;
        s.show_file_view = true;
        s.favorites_recent_expanded = true;
        s.recent_files.push(file.clone());
    }
    h.run_steps(3);
    let rect = h
        .get_by(|n| {
            n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("r1.txt")
        })
        .rect();
    // 雙擊（press+release 同幀、兩組相鄰）。
    for _ in 0..2 {
        for pressed in [true, false] {
            h.event(Event::PointerButton {
                pos: rect.center(),
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
        h.run_steps(1);
    }
    h.run_steps(3);
    // 只開一次：r1.txt 只出現一個分頁（未因第二擊重複開啟）。
    let names: Vec<_> = h
        .state()
        .tabs
        .iter()
        .map(|t| t.doc.display_name())
        .collect();
    assert_eq!(
        names.iter().filter(|n| **n == "r1.txt").count(),
        1,
        "雙擊最近列只應開啟一次（tabs={names:?}）"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 拖動排序：群組行可重排（松手才落位，死區不動）。
#[test]
fn test_file_view_drag_reorders_groups() {
    let mut h = harness();
    {
        let s = &mut h.state_mut().settings;
        s.show_file_view = true;
        s.favorites
            .push(crate::core::favorites::FavoriteGroup::new("甲組"));
        s.favorites
            .push(crate::core::favorites::FavoriteGroup::new("乙組"));
    }
    h.run_steps(3);
    let names = |h: &Harness<'static, App>| -> Vec<String> {
        h.state()
            .settings
            .favorites
            .iter()
            .map(|g| g.name.clone())
            .collect()
    };
    assert_eq!(names(&h), vec!["甲組", "乙組"]);
    drag_row(&mut h, "甲組", "乙組");
    assert_eq!(names(&h), vec!["乙組", "甲組"], "拖動後群組順序應改變");
    // 死區：把乙組拖回自己腳底（同位置）不會再動
    drag_row(&mut h, "乙組", "乙組");
    assert_eq!(names(&h), vec!["乙組", "甲組"], "死區落點不得改變順序");
}

/// 拖動跨組：檔案移到其他群組末尾時自訂顯示名跟著走；目標已含同一檔案時拒絕。
#[test]
fn test_file_view_drag_moves_item_between_groups_and_refuses_duplicates() {
    let dir = std::env::temp_dir().join(format!("madedit-fav-drag-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let a = dir.join("a.txt");
    let b = dir.join("b.txt");
    std::fs::write(&a, "a").unwrap();
    std::fs::write(&b, "b").unwrap();

    let mut h = harness();
    {
        let s = &mut h.state_mut().settings;
        s.show_file_view = true;
        let mut g1 = crate::core::favorites::FavoriteGroup::new("甲組");
        g1.add(a.clone());
        g1.add(b.clone());
        g1.items[1].rename("乙檔案");
        s.favorites.push(g1);
        s.favorites
            .push(crate::core::favorites::FavoriteGroup::new("乙組"));
    }
    h.run_steps(3);
    // b.txt（顯示名「乙檔案」）拖到空群組「乙組」標題行 → 追加到末尾，自訂名保留
    drag_row(&mut h, "乙檔案", "乙組");
    {
        let fav = &h.state().settings.favorites;
        assert_eq!(fav[0].items.len(), 1, "來源群組應少一項");
        assert_eq!(fav[1].items.len(), 1);
        assert_eq!(fav[1].items[0].file_name(), "b.txt");
        assert_eq!(
            fav[1].items[0].name.as_deref(),
            Some("乙檔案"),
            "自訂顯示名應跟著項目走"
        );
    }
    // 重複拒絕：把 a.txt 拖到已含 a.txt 的群組 → 不動
    let mut g = crate::core::favorites::FavoriteGroup::new("丙組");
    g.add(a.clone());
    g.items[0].rename("丙副本"); // 同一路徑只換顯示名，讓來源行「a.txt」的查詢唯一
    h.state_mut().settings.favorites.push(g);
    h.run_steps(2);
    // a.txt 顯示為檔名
    drag_row(&mut h, "a.txt", "丙組");
    {
        let fav = &h.state().settings.favorites;
        assert_eq!(fav[0].items.len(), 1, "拒絕時來源群組不得變動");
        assert_eq!(fav[2].items.len(), 1, "拒絕時目標群組不得變動");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// 「最近存取」行拖入群組：落地後加入群組並從最近清單移除（照搬 MTT 語義）。
#[test]
fn test_file_view_drag_recent_row_into_group() {
    let dir = std::env::temp_dir().join(format!("madedit-recent-drag-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let r = dir.join("recent.txt");
    std::fs::write(&r, "r").unwrap();

    let mut h = harness();
    {
        let s = &mut h.state_mut().settings;
        s.show_file_view = true;
        s.favorites_recent_expanded = true;
        s.favorites
            .push(crate::core::favorites::FavoriteGroup::new("甲組"));
        s.recent_files.push(r.clone());
    }
    h.run_steps(3);
    drag_row(&mut h, "recent.txt", "甲組");
    {
        let st = &h.state().settings;
        assert!(st.recent_files.is_empty(), "落地後應從最近清單移除");
        assert_eq!(st.favorites[0].items.len(), 1);
        assert_eq!(st.favorites[0].items[0].path, r, "檔案應以完整路徑加入群組");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// 切換編輯器分頁即視為「存取」：最近存取清單把啟用中的檔案移到最前面。
#[test]
fn test_switching_tabs_moves_the_active_file_to_recent_access_top() {
    let dir = std::env::temp_dir().join(format!("madedit-recent-activate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let first = dir.join("one.txt");
    let second = dir.join("two.txt");
    std::fs::write(&first, "one").unwrap();
    std::fs::write(&second, "two").unwrap();

    let mut h = harness();
    h.state_mut().open_path(&first);
    h.state_mut().open_path(&second);
    h.run_steps(3);
    let recent = |h: &Harness<'static, App>| -> Vec<String> {
        h.state()
            .settings
            .recent_files
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect()
    };
    assert_eq!(
        recent(&h),
        vec!["two.txt", "one.txt"],
        "前置：後開的 two.txt 在最前面"
    );
    // 點編輯器分頁標題切回 one.txt
    h.get_by(|n| n.role() == egui::accesskit::Role::Tab && n.label().as_deref() == Some("one.txt"))
        .click();
    h.run_steps(3);
    assert_eq!(
        recent(&h),
        vec!["one.txt", "two.txt"],
        "切換分頁後最近存取應即時刷新"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 關閉最後一個分頁後留下空白工作區：不自動開新檔、不結束程式，文件命令不會動作。
#[test]
fn test_closing_the_last_tab_leaves_an_empty_workspace_and_keeps_the_window_open() {
    let mut h = harness();
    assert_eq!(h.state().tabs.len(), 1);
    h.state_mut().pending.push(C::Close);
    h.run_steps(3);
    assert!(
        h.state().tabs.is_empty(),
        "最後一個分頁關閉後不得自動建立未命名文件"
    );
    assert!(!h.state().allow_close, "關閉分頁不得結束程式");
    assert!(h.state().confirm.is_none());
    assert!(
        h.query_all_by(|n| n.role() == egui::accesskit::Role::Label
            && n.value().as_deref() == Some("沒有開啟的檔案"))
            .count()
            >= 1,
        "the empty workspace should say that no file is open"
    );
    // 需要文件內容的命令不會開啟對話框或操作替代文件
    h.state_mut().pending.push(C::WordCount);
    h.run_steps(3);
    assert!(
        h.state().dialog.is_none(),
        "文件命令在沒有文件時不得開啟對話框"
    );
    h.state_mut().pending.push(C::Find);
    h.run_steps(3);
    assert!(!h.state().find.visible, "沒有文件時不得開啟尋找列");
    // 新增檔案可回到一般編輯
    h.state_mut().pending.push(C::New);
    h.run_steps(3);
    assert_eq!(h.state().tabs.len(), 1);
    assert!(
        h.query_all_by(|n| n.role() == egui::accesskit::Role::Tab
            && n.label().is_some_and(|l| l.starts_with("未命名")))
            .count()
            >= 1
    );
}

/// 開啟 .ps1 時自動套用內建的 PowerShell 語法。
#[test]
fn test_powershell_script_opens_with_the_bundled_syntax() {
    let dir = std::env::temp_dir().join(format!("madedit-powershell-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("script.ps1");
    std::fs::write(&file, "# comment\nGet-ChildItem -Path $env:PATH\n").unwrap();
    let mut h = harness();
    h.state_mut().open_path(&file);
    h.run_steps(3);
    assert_eq!(h.state().doc().syntax, "PowerShell");
    assert!(h.state().doc().path.is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 資源管理器頁籤：懶載入目錄樹可展開到指定資料夾；篩選（Enter 等價 >）
/// 只把選中資料夾裡匹配的檔案以葉節點顯示在樹中，未匹配的檔案不出現。
#[test]
fn test_explorer_tree_expands_and_filter_shows_matching_files() {
    use egui::accesskit::Role;
    use egui_kittest::kittest::NodeT;
    let fixture = tempfile::tempdir().unwrap();
    let dir = fixture.path().to_path_buf();
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    std::fs::write(dir.join("a.txt"), "a").unwrap();
    std::fs::write(dir.join("b.rs"), "b").unwrap();

    // 每幀 50ms：兩次點擊相距 50ms，落在 egui 的雙擊判定時間內。
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_pixels_per_point(1.0)
        .with_step_dt(0.05)
        .with_size([1000.0, 700.0])
        .build_eframe(|cc| App::new(cc, Vec::new(), None));
    h.state_mut().settings.ui_language = crate::core::settings::UiLanguage::ZhTw;
    h.state_mut().settings.show_file_view = true;
    h.state_mut().explorer.set_test_root(dir.clone());
    h.state_mut().explorer.expanded.insert(dir.clone());
    h.state_mut().explorer.selected = Some(dir.clone());
    h.run_steps(3);
    h.get_by(|n| n.role() == Role::Tab && n.label().as_deref() == Some("資源管理器"))
        .click();
    h.run_steps(3);
    // 純樹形態且未篩選：選中資料夾直接掛出完整內容（子資料夾 + 檔案）。
    let button_labels = |h: &Harness<'static, App>| -> Vec<String> {
        h.get_all_by_role(Role::Button)
            .map(|n| n.accesskit_node().label().unwrap_or_default())
            .collect()
    };
    h.get_by_label("執行篩選");
    assert!(
        button_labels(&h).iter().any(|l| l == "sub"),
        "子資料夾 sub 應顯示"
    );
    assert!(
        button_labels(&h).iter().any(|l| l == "a.txt"),
        "未篩選時應顯示全部檔案（a.txt）"
    );
    assert!(
        button_labels(&h).iter().any(|l| l == "b.rs"),
        "未篩選時應顯示全部檔案（b.rs）"
    );
    // 點一下篩選框（畫面上有兩個 TextInput：編輯區搜尋框 + 篩選框；篩選框在左側面板）、輸入 *.txt、按 Enter。
    let input = h
        .get_all_by_role(Role::TextInput)
        .min_by_key(|n| n.rect().left().to_bits())
        .unwrap();
    let at = input.rect().center();
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: at,
            button: eframe::egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::default(),
        });
    }
    h.run_steps(2);
    type_text(&mut h, "*.txt");
    h.key_down(egui::Key::Enter);
    h.run_steps(3);
    assert_eq!(h.state().explorer.filter_applied, "*.txt", "篩選詞應已生效");
    // 匹配檔案出現為葉節點；未匹配檔案不出現；子資料夾仍在。
    let labels = button_labels(&h);
    assert!(
        labels.iter().any(|l| l == "a.txt"),
        "匹配檔案應顯示為葉節點"
    );
    assert!(!labels.iter().any(|l| l == "b.rs"), "未匹配檔案不得出現");
    assert!(labels.iter().any(|l| l == "sub"), "子資料夾不受篩選影響");

    // ── 分欄模式：勾選 ▣ 後出現下半部列表（四欄表頭 + 檔案列）；雙擊資料夾進入。
    h.get_by(|n| n.role() == Role::CheckBox && n.label().as_deref() == Some("分欄顯示資料夾內容"))
        .click();
    // 等 12 幀（0.6s）：讓先前的點擊滑出 egui 的雙擊判定窗口，否則雙擊會被計為三擊（count=3）。
    h.run_steps(12);
    let list_labels = button_labels(&h);
    // 分欄時樹是純資料夾清單（檔案只在下方列表出現）：a.txt 僅 1 個節點。
    assert_eq!(
        list_labels.iter().filter(|l| l.as_str() == "a.txt").count(),
        1,
        "分欄時 a.txt 只出現在列表"
    );
    assert!(
        !list_labels.iter().any(|l| l == "b.rs"),
        "列表中未匹配檔案不得出現"
    );
    // 雙擊列表中的 sub 資料夾：進入 = 選中跳轉。
    // 限定可視區域：Temp 下可能有恰好也叫 "sub" 的目錄（樹被裁剪也註冊節點）。
    let sub = h
        .get_all_by(|n| n.role() == Role::Button && n.label().as_deref() == Some("sub"))
        .filter(|n| n.rect().top() < 700.0)
        .max_by_key(|n| n.rect().top().to_bits())
        .unwrap();
    let at = sub.rect().center();
    // 與 test_double_clicking_a_tab_title 完全相同的節奏：press+release 同幀、兩組相鄰。
    for _ in 0..2 {
        h.event(Event::PointerMoved(at));
        h.run_steps(1);
        for pressed in [true, false] {
            h.event(Event::PointerButton {
                pos: at,
                button: eframe::egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::default(),
            });
        }
        h.run_steps(1);
    }
    h.run_steps(2);
    assert_eq!(
        h.state().explorer.selected.as_deref(),
        Some(dir.join("sub").as_path()),
        "雙擊列表資料夾應進入"
    );

    // 「..」上層列：單擊回到父資料夾（ex-fixture）。
    h.run_steps(8); // 讓先前點擊滑出雙擊/三擊判定窗口
    h.get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some(".."))
        .click();
    h.run_steps(3);
    assert_eq!(
        h.state().explorer.selected.as_deref(),
        Some(dir.as_path()),
        "「..」應回到上層資料夾"
    );

    // ── 表頭點擊排序：點「修改日期」欄頭切到該欄，再點切換升降序，點「名稱」欄頭復原。
    let header = h.get_by(|n| {
        n.role() == Role::Button && n.label().as_deref() == Some("名稱|修改日期|類型|大小")
    });
    let hr = header.rect();
    // 名稱欄寬 = max(最長檔名自然寬, 120)；fixture 檔名很短，故為 120。
    let name_click = egui::pos2(hr.left() + 20.0, hr.center().y);
    let date_click = egui::pos2(hr.left() + 6.0 + 120.0 + 10.0, hr.center().y);
    let click_at = |h: &mut Harness<'static, App>, pos: egui::Pos2| {
        h.event(Event::PointerMoved(pos));
        h.run_steps(1);
        for pressed in [true, false] {
            h.event(Event::PointerButton {
                pos,
                button: eframe::egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::default(),
            });
        }
        h.run_steps(2);
    };
    click_at(&mut h, date_click);
    assert_eq!(
        h.state().explorer.sort_column,
        1,
        "點修改日期欄頭應切到該欄排序"
    );
    assert!(!h.state().explorer.sort_descending, "首次切換為升冪");
    h.run_steps(8); // 滑出雙擊判定窗口
    click_at(&mut h, date_click);
    assert!(h.state().explorer.sort_descending, "再點同欄應切換為降冪");
    h.run_steps(8);
    click_at(&mut h, name_click);
    assert_eq!(
        (
            h.state().explorer.sort_column,
            h.state().explorer.sort_descending
        ),
        (0, false),
        "點名稱欄頭應回到名稱升冪"
    );

    // ── 欄寬可用滑鼠拖拽調整：把「名稱」欄右緣往右拖 60，名稱欄變寬並記入設定。
    let hr = h
        .get_by(|n| {
            n.role() == Role::Button && n.label().as_deref() == Some("名稱|修改日期|類型|大小")
        })
        .rect();
    // fixture 檔名很短，名稱欄寬 = 下限 120；邊界在 x = 左緣 + 6 + 120。
    let edge = egui::pos2(hr.left() + 6.0 + 120.0, hr.center().y);
    h.event(Event::PointerMoved(edge));
    h.run_steps(1);
    h.event(Event::PointerButton {
        pos: edge,
        button: eframe::egui::PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::default(),
    });
    h.run_steps(1);
    h.event(Event::PointerMoved(egui::pos2(edge.x + 60.0, edge.y)));
    h.run_steps(1);
    h.event(Event::PointerButton {
        pos: egui::pos2(edge.x + 60.0, edge.y),
        button: eframe::egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::default(),
    });
    h.run_steps(3);
    let w = h.state().explorer.col_widths[0];
    assert!((w - 180.0).abs() < 30.0, "拖拽名稱欄邊界應加寬（得到 {w}）");
    assert!(
        h.state()
            .settings
            .explorer
            .col_widths
            .first()
            .copied()
            .unwrap_or(0.0)
            > 0.0,
        "拖拽結束應寫入設定"
    );

    // ── 取消勾選分欄：樹恢復純樹形態並刷新所選資料夾的篩選檔案葉節點。
    h.get_by(|n| n.role() == Role::CheckBox && n.label().as_deref() == Some("分欄顯示資料夾內容"))
        .click();
    h.run_steps(3);
    assert!(!h.state().explorer.split, "前置：分欄應已關閉");
    let tree_after_uncheck = button_labels(&h);
    assert!(
        tree_after_uncheck.iter().any(|l| l == "a.txt"),
        "取消分欄後樹應刷新出所選資料夾的檔案：{tree_after_uncheck:?}"
    );
}

/// 「以圖形預覽（SVG）」勾選狀態：勾選後打開 .svg 直接以圖形顯示；
/// 取消勾選會立即關閉目前的圖形預覽分頁並回到文字。
#[test]
fn test_svg_auto_preview_opens_graphic_on_open() {
    let dir = std::env::temp_dir().join(format!("madedit-svg-auto-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("pic.svg");
    std::fs::write(&file, r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="40" height="20" fill="#2266aa"/></svg>"##).unwrap();

    let mut h = harness();
    h.state_mut().settings.auto_preview = true;
    h.state_mut().open_path(&file);
    h.run_steps(3);
    assert!(
        h.state().is_svg_preview_tab(),
        "勾選狀態下打開 svg 應直接顯示圖形"
    );
    assert!(h.state().tabs[0].svg_preview.is_some(), "應已建立圖形預覽");
    h.get_by_label("放大（Ctrl+滾輪）");

    // 關閉目前分頁預覽：只關閉預覽分頁，不改寫開檔自動預覽選項
    h.state_mut().pending.push(C::PreviewAuto);
    h.run_steps(3);
    assert!(
        h.state().settings.auto_preview,
        "關閉單次預覽不應改寫選項設定"
    );
    assert!(
        h.state().tabs[0].svg_preview.is_none(),
        "再點一次應關閉圖形預覽"
    );
    assert!(!h.state().is_svg_preview_tab());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 開檔自動預覽選項：預設關閉（打開 .md 停留在編輯區）；
/// 開啟該選項後打開 .md 直接進入預覽；單次切換「預覽」只關開目前分頁，不改寫選項。
#[test]
fn test_md_auto_preview_opens_preview_on_open() {
    let dir = std::env::temp_dir().join(format!("madedit-md-auto-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("doc.md");
    std::fs::write(&file, "# 標題\n\n內文\n").unwrap();

    let mut h = harness();
    assert!(!h.state().settings.auto_preview, "開檔自動預覽預設必須關閉");
    h.state_mut().open_path(&file);
    h.run_steps(3);
    assert!(!h.state().is_preview_tab(), "預設打開 .md 不得自動跳到預覽");
    assert!(h.state().tabs[0].md_preview.is_none());
    h.state_mut().pending.push(C::Close);
    h.run_steps(2);

    h.state_mut().settings.auto_preview = true;
    h.state_mut().open_path(&file);
    h.run_steps(3);
    assert!(
        h.state().is_preview_tab(),
        "開啟自動預覽選項後打開 .md 應直接進入預覽"
    );
    assert!(
        h.state().tabs[0].md_preview.is_some(),
        "應已建立 Markdown 預覽"
    );

    // 關閉目前分頁預覽：只關閉預覽分頁，不改寫開檔自動預覽選項
    h.state_mut().pending.push(C::PreviewAuto);
    h.run_steps(3);
    assert!(
        h.state().settings.auto_preview,
        "關閉單次預覽不應改寫選項設定"
    );
    assert!(h.state().tabs[0].md_preview.is_none(), "再點一次應關閉預覽");
    assert!(!h.state().is_preview_tab());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 「以圖形預覽（圖片）」勾選狀態：勾選後打開 .bmp 直接以圖形顯示；
/// 取消勾選會關閉圖片預覽分頁。
#[test]
fn test_img_auto_preview_opens_graphic_on_open() {
    // 最小 2×2 24bpp BMP（紅/綠交錯，列需補齊 4 位元組）
    fn tiny_bmp() -> Vec<u8> {
        let (w, h, row) = (2u32, 2u32, 8u32);
        let datasize = row * h;
        let mut b = Vec::new();
        b.extend_from_slice(b"BM");
        b.extend_from_slice(&(54 + datasize).to_le_bytes());
        b.extend_from_slice(&[0, 0, 0, 0]);
        b.extend_from_slice(&54u32.to_le_bytes());
        b.extend_from_slice(&40u32.to_le_bytes());
        b.extend_from_slice(&(w as i32).to_le_bytes());
        b.extend_from_slice(&(h as i32).to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&24u16.to_le_bytes());
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(&datasize.to_le_bytes());
        b.extend_from_slice(&[0u8; 16]);
        for _ in 0..h {
            b.extend_from_slice(&[0, 0, 255, 0, 255, 0, 0, 0]);
        }
        b
    }
    let dir = std::env::temp_dir().join(format!("madedit-img-auto-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("pic.bmp");
    std::fs::write(&file, tiny_bmp()).unwrap();

    let mut h = harness();
    h.state_mut().settings.auto_preview = true;
    h.state_mut().open_path(&file);
    h.run_steps(4);
    assert!(
        h.state().is_img_preview_tab(),
        "勾選狀態下打開 bmp 應直接顯示圖形"
    );
    assert!(h.state().tabs[0].img_preview.is_some(), "應已建立圖片預覽");

    // 關閉目前分頁預覽：只關閉預覽分頁，不改寫開檔自動預覽選項
    h.state_mut().pending.push(C::PreviewAuto);
    h.run_steps(3);
    assert!(
        h.state().settings.auto_preview,
        "關閉單次預覽不應改寫選項設定"
    );
    assert!(
        h.state().tabs[0].img_preview.is_none(),
        "再點一次應關閉圖片預覽"
    );
    assert!(!h.state().is_img_preview_tab());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 開啟「其他程式修改時自動重新載入」後，沒有未存檔修改的文件會直接重讀。
#[test]
fn test_auto_reload_external_reloads_unmodified_files() {
    let dir = std::env::temp_dir().join(format!("madedit-auto-reload-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("a.txt");
    std::fs::write(&file, "one").unwrap();
    let mut h = harness();
    h.state_mut().open_path(&file);
    h.state_mut().settings.auto_reload_external = true;
    h.run_steps(2);
    std::fs::write(&file, "two longer").unwrap();
    h.state_mut().check_disk_changes();
    h.run_steps(2);
    assert_eq!(text(&mut h), "two longer");
    assert!(!h.state().tabs[0].disk_changed, "自動載入後不應再顯示提示");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 關閉自動載入時保留原本的提示流程：只標記外部修改，不取代目前內容。
#[test]
fn test_external_changes_keep_the_prompt_when_auto_reload_is_off() {
    let dir = std::env::temp_dir().join(format!("madedit-auto-off-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("a.txt");
    std::fs::write(&file, "one").unwrap();
    let mut h = harness();
    h.state_mut().open_path(&file);
    h.run_steps(2);
    assert!(!h.state().settings.auto_reload_external);
    std::fs::write(&file, "two longer").unwrap();
    h.state_mut().check_disk_changes();
    h.run_steps(2);
    assert!(h.state().tabs[0].disk_changed, "關閉自動載入時應顯示提示");
    assert_eq!(text(&mut h), "one");
    // 稍後才開啟選項：已經顯示提示且沒有未存檔修改的分頁也要自動載入。
    h.state_mut().settings.auto_reload_external = true;
    h.state_mut().check_disk_changes();
    h.run_steps(2);
    assert_eq!(text(&mut h), "two longer");
    assert!(!h.state().tabs[0].disk_changed);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 自動載入不得覆蓋未存檔的編輯：仍保留外部修改提示。
#[test]
fn test_auto_reload_external_never_discards_unsaved_edits() {
    let dir = std::env::temp_dir().join(format!("madedit-auto-dirty-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("a.txt");
    std::fs::write(&file, "one").unwrap();
    let mut h = harness();
    h.state_mut().open_path(&file);
    h.state_mut().settings.auto_reload_external = true;
    h.run_steps(2);
    h.state_mut().doc_mut().replace_all_text("local one");
    assert!(
        h.state().doc().is_modified(),
        "editing must mark the document modified"
    );
    std::fs::write(&file, "two longer").unwrap();
    assert!(
        h.state().doc().changed_on_disk(),
        "the external write must be detected"
    );
    h.state_mut().check_disk_changes();
    h.run_steps(2);
    assert!(h.state().tabs[0].disk_changed, "有未存檔修改時必須保留提示");
    assert!(text(&mut h).contains("local"), "自動載入不得丟棄未存檔內容");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 自動重新載入保留目前的捲動列，不跳回游標或文件開頭。
#[test]
fn test_reload_keeps_the_visible_scroll_row() {
    let dir = std::env::temp_dir().join(format!("madedit-reload-scroll-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("long.txt");
    let content: String = (0..200).map(|i| format!("line {i}\n")).collect();
    std::fs::write(&file, &content).unwrap();
    let mut h = harness();
    h.state_mut().open_path(&file);
    h.state_mut().settings.auto_reload_external = true;
    h.run_steps(3);
    h.state_mut().tab_mut().view.top_row = 40;
    h.state_mut().tab_mut().view.ensure_visible = false;
    h.run_steps(1);
    assert_eq!(h.state_mut().tab_mut().view.top_row, 40);
    let changed: String = (0..200).map(|i| format!("changed {i}\n")).collect();
    std::fs::write(&file, changed).unwrap();
    h.state_mut().check_disk_changes();
    h.run_steps(2);
    assert!(text(&mut h).starts_with("changed 0"));
    assert_eq!(
        h.state_mut().tab_mut().view.top_row,
        40,
        "重新載入後應保留捲動列"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 連續兩次外部修改都自動載入後，點擊編輯區不應 panic，且版本必須持續前進。
#[test]
fn test_two_auto_reloads_then_a_click_do_not_panic() {
    let dir = std::env::temp_dir().join(format!("madedit-reload-twice-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("twice.txt");
    let content: String = (0..300).map(|i| format!("first {i}\n")).collect();
    std::fs::write(&file, content).unwrap();
    let mut h = harness();
    h.state_mut().open_path(&file);
    h.state_mut().settings.auto_reload_external = true;
    h.run_steps(3);
    h.state_mut().tab_mut().view.top_row = 40;
    h.state_mut().tab_mut().view.ensure_visible = false;
    h.run_steps(1);
    let v0 = h.state().doc().version;
    let first: String = (0..300).map(|i| format!("second {i}\n")).collect();
    std::fs::write(&file, first).unwrap();
    h.state_mut().check_disk_changes();
    h.run_steps(2);
    let v1 = h.state().doc().version;
    let second: String = (0..300).map(|i| format!("third {i}\n")).collect();
    std::fs::write(&file, second).unwrap();
    h.state_mut().check_disk_changes();
    h.run_steps(2);
    assert!(
        v1 > v0 && h.state().doc().version > v1,
        "每次重新載入都要更新版本"
    );
    assert!(text(&mut h).starts_with("third 0"));
    let pos = egui::pos2(600.0, 350.0);
    h.event(Event::PointerMoved(pos));
    h.event(Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    h.event(Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(3);
    assert_eq!(h.state_mut().tab_mut().view.top_row, 40);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 切換到某個分頁時立即檢查它的外部修改，不必等輪詢。
#[test]
fn test_switching_to_a_tab_refreshes_its_external_change() {
    let dir = std::env::temp_dir().join(format!("madedit-activate-reload-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let first = dir.join("first.txt");
    let second = dir.join("second.txt");
    std::fs::write(&first, "first").unwrap();
    std::fs::write(&second, "second").unwrap();
    let mut h = harness();
    h.state_mut().settings.auto_reload_external = true;
    h.state_mut().open_path(&first);
    h.state_mut().open_path(&second);
    h.run_steps(2);
    std::fs::write(&first, "first changed elsewhere").unwrap();
    h.state_mut().activate(0);
    h.run_steps(2);
    assert_eq!(text(&mut h), "first changed elsewhere");
    assert!(!h.state().tabs[0].disk_changed);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 開啟 .nut 時自動套用內建的 Squirrel 語法。
#[test]
fn test_squirrel_script_opens_with_the_bundled_syntax() {
    let dir = std::env::temp_dir().join(format!("madedit-squirrel-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("ai.nut");
    std::fs::write(
        &file,
        "// enemy AI\nclass Enemy extends Entity {\n    function update() { return 1; }\n}\n",
    )
    .unwrap();
    let mut h = harness();
    h.state_mut().open_path(&file);
    h.run_steps(3);
    // .nut 在狀態欄顯示為 nut（高亮仍是內建的 Squirrel 語法）
    assert_eq!(h.state().doc().syntax, "nut");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 開啟 .ini 時自動套用內建的 INI 語法。
#[test]
fn test_ini_file_opens_with_the_bundled_syntax() {
    let dir = std::env::temp_dir().join(format!("madedit-ini-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("config.ini");
    std::fs::write(&file, "; settings\n[Info]\nNum=1\n").unwrap();
    let mut h = harness();
    h.state_mut().open_path(&file);
    h.run_steps(3);
    assert_eq!(h.state().doc().syntax, "INI");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 編輯器分頁支援拖動排序：把右邊的分頁拖到左邊，順序與激活狀態一起跟著走。
#[test]
fn test_dragging_a_tab_reorders_tabs() {
    let dir = std::env::temp_dir().join(format!("madedit-tab-drag-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let first = dir.join("one.txt");
    let second = dir.join("two.txt");
    std::fs::write(&first, "one").unwrap();
    std::fs::write(&second, "two").unwrap();

    let mut h = harness();
    h.state_mut().open_path(&first);
    h.state_mut().open_path(&second);
    h.run_steps(3);
    let names = |h: &Harness<'static, App>| -> Vec<String> {
        h.state()
            .tabs
            .iter()
            .map(|t| t.doc.display_name().to_string())
            .collect()
    };
    assert_eq!(names(&h), vec!["one.txt", "two.txt"]);
    assert_eq!(h.state().active, 1, "前置：two.txt 是激活分頁");
    // 按下 two.txt → 拖到 one.txt 上 → 放開
    let src = h
        .get_by(|n| {
            n.role() == egui::accesskit::Role::Tab && n.label().as_deref() == Some("two.txt")
        })
        .rect();
    let dst = h
        .get_by(|n| {
            n.role() == egui::accesskit::Role::Tab && n.label().as_deref() == Some("one.txt")
        })
        .rect();
    h.event(Event::PointerButton {
        pos: src.center(),
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(2);
    h.event(Event::PointerMoved(dst.center()));
    h.run_steps(2);
    h.event(Event::PointerButton {
        pos: dst.center(),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(2);
    assert_eq!(names(&h), vec!["two.txt", "one.txt"], "拖動後順序應改變");
    assert_eq!(h.state().active, 0, "激活狀態應跟著被拖動的分頁走");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 運行腳本：直譯器輸出串流到底部面板，並顯示退出碼。
/// 直譯器用系統必備的 cmd（僅 Windows 測試），不依賴 ZSSQConsole/python 是否安裝。
#[cfg(windows)]
#[test]
fn test_run_script_streams_output_to_the_panel() {
    let dir = std::env::temp_dir().join(format!("madedit-run-script-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("sample.nut");
    std::fs::write(&file, "print(1)").unwrap();

    let mut h = harness();
    h.state_mut().open_path(&file);
    h.run_steps(2);
    // 直接驅動 runner；測試用系統必備的 cmd，不依賴 ZSSQConsole/python 是否安裝
    let runner = &mut h.state_mut().runner;
    runner.show = true;
    let launched = runner
        .start_process(
            "cmd",
            &["/C".into(), "type".into(), file.display().to_string()],
            Some(dir.as_path()),
        )
        .is_ok();
    assert!(launched, "cmd must be available on Windows");
    for _ in 0..200 {
        h.state_mut().runner.poll(&eframe::egui::Context::default());
        h.run_steps(1);
        if !h.state().runner.running {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let lines = h.state_mut().runner.text.clone();
    assert!(lines.contains("print(1)"), "面板應顯示檔案內容：{lines}");
    assert_eq!(h.state_mut().runner.exit, Some(Ok(0)));
    let _ = std::fs::remove_dir_all(&dir);
}

/// F5 運行 .bat：cmd 以 .bat 所在資料夾為當前目錄（%CD% 即為證明）。
#[cfg(windows)]
#[test]
fn test_run_script_bat_uses_its_folder_as_cwd() {
    let dir = std::env::temp_dir().join(format!("madedit-run-bat-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("show-cwd.bat");
    std::fs::write(&file, "@echo off\r\necho %CD%\r\n").unwrap();

    let mut h = harness();
    h.state_mut().open_path(&file);
    h.run_steps(2);
    // Same assembly as run_script: script_command(".bat") runs the file itself, cwd = its folder
    let (program, args) =
        super::runner::script_command(".bat", &file).expect(".bat must map to a command");
    let runner = &mut h.state_mut().runner;
    runner.show = true;
    assert!(
        runner
            .start_process(&program, &args, Some(dir.as_path()))
            .is_ok()
    );
    for _ in 0..200 {
        h.state_mut().runner.poll(&eframe::egui::Context::default());
        h.run_steps(1);
        if !h.state().runner.running {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let lines = h.state_mut().runner.text.clone();
    let dir_norm = dir.to_string_lossy().trim_end_matches('\\').to_lowercase();
    assert!(
        lines.to_lowercase().contains(&dir_norm),
        "輸出應包含 .bat 所在資料夾（%CD%）: {lines}"
    );
    assert_eq!(h.state_mut().runner.exit, Some(Ok(0)));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A running script must keep the event loop alive even while the window is hidden:
/// eframe stops running `App::ui` then, so `App::logic` keeps a slow (500 ms)
/// keep-alive repaint request going, the reader threads wake the UI with an
/// immediate request when output arrives or the child exits, and `poll` no longer
/// schedules any timed repaint of its own.
#[test]
fn test_running_script_keeps_the_ui_alive() {
    // Long-running and silent (stdout is discarded): with the output panel closed
    // the runner itself must produce the keep-alive requests.
    #[cfg(windows)]
    let (program, args) = (
        "cmd".to_string(),
        vec!["/C".to_string(), "ping -n 30 127.0.0.1 > nul".to_string()],
    );
    #[cfg(not(windows))]
    let (program, args) = ("sleep".to_string(), vec!["30".to_string()]);
    let mut h = harness();
    // The runner is wired to the app's context inside `App::with_settings`; record
    // the repaint requests issued through it to observe the reader threads.
    let wakeups = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    h.ctx.set_request_repaint_callback({
        let wakeups = wakeups.clone();
        move |info| {
            if let Ok(mut got) = wakeups.lock() {
                got.push(info.delay);
            }
        }
    });
    {
        let runner = &mut h.state_mut().runner;
        runner.show = false;
        runner
            .start_process(&program, &args, None)
            .expect("spawn a long-running silent script");
    }
    // With the panel closed, `App::ui`'s own 500 ms panel timer cannot fire and the
    // runner produces no output; `App::logic` must keep the loop alive.
    h.run_steps(1);
    assert!(h.state().runner.is_running(), "the script keeps running");
    let delay = h.output().viewport_output[&egui::ViewportId::ROOT].repaint_delay;
    assert!(
        delay <= std::time::Duration::from_millis(500),
        "a running script must keep a keep-alive repaint alive, got {delay:?}"
    );
    // The exact 500 ms request is the keep-alive in `App::logic` (the app's periodic
    // repaint asks for 1500 ms and other widgets use different delays), so requiring
    // it in the recorded requests makes the mutation visible.
    assert!(
        wakeups
            .lock()
            .map(|got| got.contains(&std::time::Duration::from_millis(500)))
            .unwrap_or(false),
        "App::logic must keep a 500 ms keep-alive request while a script runs"
    );
    // Poll must not schedule a timed repaint anymore (R4): a still-running runner
    // polled on a fresh context issues no repaint request at all.
    let fresh = egui::Context::default();
    let poll_hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    fresh.set_request_repaint_callback({
        let poll_hits = poll_hits.clone();
        move |_info| {
            poll_hits.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    });
    h.state_mut().runner.poll(&fresh);
    assert_eq!(
        poll_hits.load(std::sync::atomic::Ordering::Relaxed),
        0,
        "poll must not schedule repaints by itself anymore"
    );
    // The waiting thread wakes the UI when the child exits (R3): stopping the
    // script must produce an immediate (ZERO-delay) repaint request through the
    // runner's context. Clear the earlier keep-alive records BEFORE stopping, so
    // any wake-up recorded afterwards can only come from the waiting thread.
    wakeups.lock().unwrap().clear();
    h.state_mut().runner.stop();
    // The loop below must NOT advance the UI: `run_steps` drives
    // `App::logic`, whose `poll` calls `request_repaint()` itself when it reads
    // `Msg::Done`, which would fake this assertion without the waiting thread's
    // wake-up.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut exit_wake = false;
    while std::time::Instant::now() < deadline {
        if let Ok(got) = wakeups.lock()
            && got.iter().any(|d| *d == std::time::Duration::ZERO)
        {
            exit_wake = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    // Now let the UI catch up: drain the Done message and confirm the run ended.
    h.run_steps(1);
    assert!(exit_wake, "the waiting thread must wake the UI on exit");
    assert!(!h.state().runner.running, "the child stopped");
    // After the run ends, `App::logic` must stop keeping the loop alive: run two
    // steps to clear the outstanding repaint left by Done, then one more step and
    // require that no new 500 ms keep-alive request was issued.
    wakeups.lock().unwrap().clear();
    h.run_steps(2);
    wakeups.lock().unwrap().clear();
    h.run_steps(1);
    assert!(
        !wakeups
            .lock()
            .map(|got| got.contains(&std::time::Duration::from_millis(500)))
            .unwrap_or(true),
        "an idle runner must not keep a 500 ms keep-alive request alive"
    );
}

/// 運行輸出面板的輸入行：鍵入文字按 Enter 送進子程序 stdin，`set /p` 選單場景能依輸入續行。
#[cfg(windows)]
#[test]
fn test_output_panel_input_line_sends_enter_to_child_stdin() {
    let dir = std::env::temp_dir().join(format!("madedit-run-menu-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("menu.bat");
    std::fs::write(
        &file,
        "@echo off\r\nset /p choice=choose:\r\necho got [%choice%]\r\n",
    )
    .unwrap();

    let mut h = harness();
    h.state_mut().open_path(&file);
    h.run_steps(2);
    {
        let (program, args) =
            super::runner::script_command(".bat", &file).expect(".bat must map to a command");
        let runner = &mut h.state_mut().runner;
        runner.show = true;
        assert!(
            runner
                .start_process(&program, &args, Some(dir.as_path()))
                .is_ok()
        );
    }
    h.run_steps(3);
    // 輸入行在程序啟動後自動聚焦；直接鍵入「3」再按 Enter
    h.event(eframe::egui::Event::Text("3".into()));
    h.key_down(eframe::egui::Key::Enter);
    h.run_steps(2);
    println!("runner.input = {:?}", h.state().runner.input);
    println!("runner.text  = {:?}", h.state().runner.text);
    println!("running      = {}", h.state().runner.running);
    for _ in 0..200 {
        h.run_steps(1);
        if !h.state().runner.running {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let lines = h.state_mut().runner.text.clone();
    assert!(lines.contains("> 3"), "輸入應以「> 行」回顯: {lines}");
    assert!(lines.contains("got [3]"), "腳本應依輸入續行: {lines}");
    assert_eq!(h.state_mut().runner.exit, Some(Ok(0)));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Polls the runner output until `predicate` holds (each iteration runs one harness step
/// so egui keeps processing). Panics after ~10 s with the runner state for diagnosis.
fn wait_for_runner(
    h: &mut Harness<'static, App>,
    predicate: impl Fn(&super::runner::ScriptRunner) -> bool,
    what: &str,
) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while std::time::Instant::now() < deadline {
        h.run_steps(1);
        if predicate(&h.state().runner) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let runner = &h.state().runner;
    panic!(
        "timeout waiting for {what}: input={:?} text={:?}",
        runner.input, runner.text
    );
}

/// `MADEDIT-INPUT:` prefills through the real panel: typing marks the row, a protocol line
/// that arrives afterwards is ignored, Enter submits and re-enables the prefill, and a later
/// prompt is prefilled again. The script prints its protocol line only after a flag file
/// appears, so the test never depends on timing.
#[test]
fn test_output_panel_protocol_prefill_yields_to_typing_and_resumes_after_enter() {
    let dir = std::env::temp_dir().join(format!("madedit-run-protocol-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // The child waits for go2.txt before printing the protocol line; the test creates the
    // file once the user has typed, and the `shown` marker tells it when the protocol line
    // has been processed
    #[cfg(windows)]
    let (program, file, contents) = (
        "cmd",
        dir.join("prompt.bat"),
        concat!(
            "@echo off\r\nset /p go=\r\n:wait\r\nif exist go2.txt goto go2\r\n",
            "ping -n 2 -w 200 127.0.0.1 >nul\r\ngoto wait\r\n:go2\r\n",
            "echo MADEDIT-INPUT:first 1\r\necho shown\r\nset /p a=\r\n",
            "echo answered [%a%]\r\necho MADEDIT-INPUT:second 2\r\nset /p b=\r\necho answered [%b%]\r\n"
        ),
    );
    #[cfg(not(windows))]
    let (program, file, contents) = (
        "sh",
        dir.join("prompt.sh"),
        concat!(
            "read go\nwhile [ ! -f go2.txt ]; do sleep 0.2; done\n",
            "echo 'MADEDIT-INPUT:first 1'\necho shown\n",
            "read a\necho \"answered [$a]\"\necho 'MADEDIT-INPUT:second 2'\nread b\necho \"answered [$b]\"\n"
        ),
    );
    std::fs::write(&file, contents).unwrap();
    #[cfg(windows)]
    let args = vec!["/c".to_string(), file.display().to_string()];
    #[cfg(not(windows))]
    let args = vec![file.display().to_string()];

    let mut h = harness();
    h.state_mut().open_path(&file);
    h.run_steps(2);
    let runner = &mut h.state_mut().runner;
    runner.show = true;
    runner
        .start_process(program, &args, Some(dir.as_path()))
        .expect("spawn");
    h.run_steps(3);
    // A run starts with an empty row: nothing is remembered from earlier runs
    assert!(h.state().runner.input.is_empty());
    assert!(!h.state().runner.input_touched);
    // Real typing marks the row
    h.event(eframe::egui::Event::Text("x".into()));
    h.run_steps(2);
    assert_eq!(h.state().runner.input, "x");
    assert!(h.state().runner.input_touched, "typing marks the row");
    // Enter submits "x" (the child's go signal) and re-enables prefills. The child cannot
    // print its protocol line yet: go2.txt does not exist
    h.key_down(eframe::egui::Key::Enter);
    h.run_steps(2);
    assert!(
        h.state().runner.input.is_empty(),
        "a submission clears the row: {:?}",
        h.state().runner.input
    );
    assert!(
        !h.state().runner.input_touched,
        "a submission re-enables prefills"
    );
    assert!(
        h.state().runner.text.contains("> x"),
        "{:?}",
        h.state().runner.text
    );
    // The user types again before the script is allowed to print its protocol line
    h.event(eframe::egui::Event::Text("y".into()));
    h.run_steps(2);
    assert_eq!(h.state().runner.input, "y");
    assert!(h.state().runner.input_touched);
    // Now let the script print the protocol line: it is ignored and stays invisible
    std::fs::write(dir.join("go2.txt"), "").unwrap();
    wait_for_runner(
        &mut h,
        |r| r.text.contains("shown"),
        "protocol line after typing",
    );
    assert_eq!(
        h.state().runner.input,
        "y",
        "a protocol line never replaces typed text"
    );
    assert!(h.state().runner.input_touched);
    assert!(!h.state().runner.text.contains("MADEDIT-INPUT"));
    // Enter submits "y"; the script's second prompt is prefilled again after the submission
    h.key_down(eframe::egui::Key::Enter);
    h.run_steps(2);
    assert!(!h.state().runner.input_touched);
    wait_for_runner(&mut h, |r| r.input == "second 2", "second prefill");
    assert!(!h.state().runner.input_touched, "a prefill is not typing");
    // Enter submits the prefilled text unchanged; the script finishes
    h.key_down(eframe::egui::Key::Enter);
    wait_for_runner(&mut h, |r| !r.running, "exit");
    assert_eq!(h.state().runner.exit, Some(Ok(0)));
    let text = h.state().runner.text.clone();
    assert!(text.contains("answered [y"), "{text}");
    assert!(text.contains("answered [second 2"), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 無法識別的副檔名提示，不啟動程序。
#[test]
fn test_run_script_rejects_unknown_extensions() {
    let mut h = harness();
    h.state_mut().pending.push(C::RunScript);
    h.run_steps(3);
    assert!(h.state_mut().runner.exit.is_none());
    assert!(!h.state().runner.running);
}

/// 運行輸出面板顯示既有輸出與退出碼；右鍵選單可全選/複製/清空。
#[test]
fn test_output_panel_shows_lines_and_exit_code() {
    let mut h = harness();
    {
        let runner = &mut h.state_mut().runner;
        runner.show = true;
        runner.lines.push("hello output".into());
        runner.text = "hello output".into();
        runner.exit = Some(Ok(0));
        runner.elapsed = Some(0.25);
    }
    h.run_steps(3);
    // 只讀文字框內容包含輸出（可選取、可複製）
    assert!(
        h.query_all_by(|n| n.role() == egui::accesskit::Role::MultilineTextInput
            && n.value().is_some_and(|v| v.contains("hello output")))
            .next()
            .is_some(),
        "output text is shown in a selectable text box"
    );
    assert!(
        h.query_all_by(|n| n.role() == egui::accesskit::Role::Label
            && n.value().is_some_and(|v| v.contains("退出碼")))
            .next()
            .is_some()
    );
    // 結束後耗時必須是凍結值，不能繼續增加
    assert!(
        h.query_all_by(|n| n.role() == egui::accesskit::Role::Label
            && n.value().is_some_and(|v| v.contains("0.250")))
            .next()
            .is_some()
    );
    // 右鍵選單：全選／複製／清空（掛在整個面板上，空白處也能開）
    let copies = |h: &Harness<'static, App>| {
        h.query_all_by(|n| n.label().is_some_and(|l| l.contains("複製")))
            .count()
    };
    assert_eq!(
        copies(&h),
        1,
        "only the toolbar has 複製 before the menu opens"
    );
    let open_menu = |h: &mut Harness<'static, App>, pos: egui::Pos2| {
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        h.run_steps(3);
    };
    // 輸出文字框（整塊面板都能叫出選單）
    let output_rect = h
        .get_by(|n| n.role() == egui::accesskit::Role::MultilineTextInput)
        .rect();
    open_menu(&mut h, output_rect.center());
    let select_all = |n: &egui_kittest::kittest::AccessKitNode<'_>| {
        n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("　 全選")
    };
    let menu_copy = |n: &egui_kittest::kittest::AccessKitNode<'_>| {
        n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("　 複製")
    };
    let menu_clear = |n: &egui_kittest::kittest::AccessKitNode<'_>| {
        n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("　 清空")
    };
    assert!(
        h.query_all_by(select_all).next().is_some(),
        "context menu shows select-all"
    );
    assert_eq!(copies(&h), 2, "context menu adds 複製");
    assert!(
        h.query_all_by(menu_clear).next().is_some(),
        "context menu shows clear"
    );
    // 全選：文字框取得焦點，之後可直接 Ctrl+C
    h.get_by(select_all).click();
    h.run_steps(3);
    assert!(
        h.get_by(|n| n.role() == egui::accesskit::Role::MultilineTextInput)
            .is_focused(),
        "select-all focuses the output text box"
    );
    // 複製：未選取時複製全文，並在狀態列回報
    open_menu(&mut h, output_rect.center());
    h.get_by(menu_copy).click();
    h.run_steps(3);
    assert!(
        h.state()
            .status
            .as_ref()
            .is_some_and(|(m, _)| m.contains("已複製輸出到剪貼簿")),
        "copy reports in the status bar"
    );
    // 清空：輸出與結束狀態一起清除
    open_menu(&mut h, output_rect.center());
    h.get_by(menu_clear).click();
    h.run_steps(2);
    assert!(h.state().runner.text.is_empty());
    assert!(h.state().runner.lines.is_empty());
    assert!(h.state().runner.exit.is_none());
}

/// 代碼折疊：全部折疊縮短顯示列、游標所在區塊自動展開、全部展開還原。
#[test]
fn test_code_folding_commands_shrink_and_restore_rows() {
    let dir = std::env::temp_dir().join(format!("madedit-fold-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("blocks.nut");
    std::fs::write(&file, "func a() {\n    step();\n}\n\nfunc b() {\n}\n").unwrap();
    let mut h = harness();
    h.state_mut().settings.code_folding = true;
    h.state_mut().open_path(&file);
    h.run_steps(3);
    let rows = |h: &Harness<'static, App>| {
        let state = h.state();
        state.tabs[state.active].view.row_count(&state.doc().editor)
    };
    assert_eq!(rows(&h), 7);
    h.state_mut().pending.push(C::FoldAll);
    h.run_steps(3);
    assert!(h.state().tabs[h.state().active].view.has_folds());
    assert_eq!(rows(&h), 4, "both brace blocks collapse");
    // 游標進入折疊區時該區塊自動展開，游標不會停在隱藏行
    h.state_mut()
        .doc_mut()
        .editor
        .move_caret_to(crate::core::editor::TextPosition::new(1, 0), false);
    h.run_steps(3);
    assert_eq!(rows(&h), 6, "the folded block holding the caret unfolds");
    assert!(
        h.state().tabs[h.state().active].view.has_folds(),
        "the other block stays folded"
    );
    h.state_mut().pending.push(C::UnfoldAll);
    h.run_steps(3);
    assert_eq!(rows(&h), 7);
    assert!(!h.state().tabs[h.state().active].view.has_folds());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Ctrl+Shift+[ 折疊游標所在區塊（預設快捷鍵）。
#[test]
fn test_fold_toggle_shortcut_folds_the_caret_block() {
    let dir = std::env::temp_dir().join(format!("madedit-fold-key-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("key.nut");
    std::fs::write(&file, "func a() {\n    one();\n    two();\n}\n").unwrap();
    let mut h = harness();
    h.state_mut().settings.code_folding = true;
    h.state_mut().open_path(&file);
    h.run_steps(3);
    let rows = |h: &Harness<'static, App>| {
        let state = h.state();
        state.tabs[state.active].view.row_count(&state.doc().editor)
    };
    let before = rows(&h);
    // 真實鍵盤上 Ctrl+Shift+[ 會同時送出「{」文字事件；快捷鍵處理後不可把字打進文件
    h.event(Event::Text("{".into()));
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::OpenBracket);
    h.run_steps(3);
    assert_eq!(rows(&h), before - 3, "the caret block collapses");
    assert!(
        text(&mut h).contains("func a() {\n    one();"),
        "the shortcut must not type a brace"
    );
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::OpenBracket);
    h.run_steps(3);
    assert_eq!(rows(&h), before, "pressing again expands it");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 游標在區塊內時，Ctrl+Shift+[ 折疊包住游標的最內層區塊並把游標移到起點。
#[test]
fn test_fold_toggle_inside_a_block_folds_the_enclosing_block() {
    let dir = std::env::temp_dir().join(format!("madedit-fold-inside-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("inside.nut");
    std::fs::write(&file, "func outer() {\n    step();\n}\n").unwrap();
    let mut h = harness();
    h.state_mut().settings.code_folding = true;
    h.state_mut().open_path(&file);
    h.run_steps(3);
    h.state_mut()
        .doc_mut()
        .editor
        .move_caret_to(crate::core::editor::TextPosition::new(1, 4), false);
    h.run_steps(2);
    let rows_before = {
        let state = h.state();
        state.tabs[state.active].view.row_count(&state.doc().editor)
    };
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::OpenBracket);
    h.run_steps(3);
    assert!(
        h.state().tabs[h.state().active].view.has_folds(),
        "the block around the caret collapses"
    );
    assert_eq!(
        h.state().doc().editor.selection.head.line,
        0,
        "the caret moves to the block header"
    );
    let rows_after = {
        let state = h.state();
        state.tabs[state.active].view.row_count(&state.doc().editor)
    };
    assert_eq!(rows_after, rows_before - 2);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 點行號右側的折疊手柄：游標原本在區塊內也能折疊（游標移到折疊頭），再點一次展開。
#[test]
fn test_gutter_click_folds_and_unfolds_with_caret_inside() {
    let dir = std::env::temp_dir().join(format!("madedit-fold-click-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("click.nut");
    std::fs::write(&file, "func a() {\n    one();\n    two();\n}\n").unwrap();
    let mut h = harness();
    h.state_mut().settings.code_folding = true;
    h.state_mut().open_path(&file);
    h.run_steps(3);
    // 游標先放進區塊內（真實使用時游標常停在這裡）
    h.state_mut()
        .doc_mut()
        .editor
        .move_caret_to(crate::core::editor::TextPosition::new(2, 4), false);
    h.run_steps(2);
    let (text_rect, visible_rows) = {
        let state = h.state();
        (
            state.tabs[state.active].view.text_rect,
            state.tabs[state.active].view.visible_rows,
        )
    };
    let row_h = text_rect.height() / visible_rows.max(1) as f32;
    let click = egui::pos2(text_rect.left() - 12.0, text_rect.top() + row_h * 0.5);
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: click,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    h.run_steps(3);
    let state = h.state();
    let tab = &state.tabs[state.active];
    assert!(
        tab.view.has_folds(),
        "clicking the gutter handle folds the block"
    );
    assert_eq!(
        tab.doc.editor.selection.head.line, 0,
        "the caret moves to the header so the fold stays"
    );
    let folded_rows = tab.view.row_count(&tab.doc.editor);
    assert!(
        folded_rows < tab.doc.editor.lines.len(),
        "hidden lines are gone from the display"
    );
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: click,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    h.run_steps(3);
    let state = h.state();
    let tab = &state.tabs[state.active];
    assert!(!tab.view.has_folds(), "a second click expands the block");
    let _ = std::fs::remove_dir_all(&dir);
}

/// .py 依縮排折疊、.ps1 依大括號折疊；兩者都由語法偵測自動啟用。
#[test]
fn test_python_and_powershell_files_fold() {
    let dir = std::env::temp_dir().join(format!("madedit-fold-lang-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let py = dir.join("sample.py");
    std::fs::write(
        &py,
        "def outer(a):\n    if a:\n        print(a)\n    return a\n\nx = 1\n",
    )
    .unwrap();
    let ps = dir.join("sample.ps1");
    std::fs::write(
        &ps,
        "function Test {\n    # { note\n    Write-Host \"ok\"\n}\n",
    )
    .unwrap();
    let mut h = harness();
    h.state_mut().settings.code_folding = true;
    h.state_mut().open_path(&py);
    h.run_steps(3);
    assert_eq!(h.state().doc().syntax, "Python");
    h.state_mut().pending.push(C::FoldAll);
    h.run_steps(3);
    {
        let state = h.state();
        let tab = &state.tabs[state.active];
        assert!(tab.view.has_folds(), "Python indentation blocks fold");
        assert!(
            tab.view.row_count(&tab.doc.editor) < tab.doc.editor.lines.len(),
            "folded Python rows are hidden"
        );
    }
    h.state_mut().pending.push(C::UnfoldAll);
    h.run_steps(2);
    h.state_mut().open_path(&ps);
    h.run_steps(3);
    assert_eq!(h.state().doc().syntax, "PowerShell");
    h.state_mut().pending.push(C::FoldAll);
    h.run_steps(3);
    {
        let state = h.state();
        let tab = &state.tabs[state.active];
        assert!(tab.view.has_folds(), "PowerShell brace blocks fold");
        assert!(
            tab.doc
                .editor
                .lines
                .iter()
                .any(|l| l.starts_with("function Test"))
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// 開啟 .svg 後可切換圖形預覽；預覽分頁與編輯分頁並存，Esc/關閉回到編輯。
/// 選單項是勾選式：勾選狀態寫入設定，之後打開 .svg 直接以圖形顯示。
#[test]
fn test_svg_preview_shows_and_closes() {
    let dir = std::env::temp_dir().join(format!("madedit-svg-preview-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("demo.svg");
    std::fs::write(&file, r##"<svg xmlns="http://www.w3.org/2000/svg" width="60" height="30"><rect width="60" height="30" fill="#336699"/></svg>"##).unwrap();
    let mut h = harness();
    h.state_mut().open_path(&file);
    h.run_steps(3);
    assert!(h.state().tabs[h.state().active].svg_preview.is_none());
    h.state_mut().pending.push(C::PreviewAuto);
    h.run_steps(4);
    assert!(
        !h.state().settings.auto_preview,
        "切換預覽不得寫入開檔自動預覽選項"
    );
    let state = h.state();
    let tab = &state.tabs[state.active];
    assert!(
        tab.svg_preview.is_some(),
        "the preview exists after the command"
    );
    assert!(state.is_svg_preview_tab(), "the SVG preview tab is active");
    let _ = &state;
    // Esc 回到編輯區
    h.key_press(Key::Escape);
    h.run_steps(3);
    let state = h.state();
    let tab = &state.tabs[state.active];
    assert!(!state.is_svg_preview_tab(), "Esc closes the preview tab");
    assert!(tab.svg_preview.is_none(), "the preview state is dropped");
    // 非 .svg 檔：不開啟圖形預覽，也不改寫自動預覽選項
    let txt = dir.join("plain.txt");
    std::fs::write(&txt, "hello").unwrap();
    h.state_mut().open_path(&txt);
    h.run_steps(3);
    h.state_mut().pending.push(C::PreviewAuto);
    h.run_steps(3);
    assert!(!h.state().settings.auto_preview);
    assert!(!h.state().is_svg_preview_tab());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 編輯器分頁右鍵選單有「預覽」項目：勾選狀態反映目前分頁是否正在預覽，且不影響全域自動預覽設定。
#[test]
fn test_tab_context_menu_has_preview_entries() {
    let dir = std::env::temp_dir().join(format!("madedit-tab-menu-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let md = dir.join("doc.md");
    std::fs::write(&md, "# hello").unwrap();
    let mut h = harness();
    h.state_mut().open_path(&md);
    h.run_steps(3);
    // 開啟分頁右鍵選單（點擊分頁標題的 context menu；分頁本體是 Role::Tab）
    let tab_label = h.state().doc().display_name();
    h.get_by(|n| {
        n.role() == egui::accesskit::Role::Tab && n.label().as_deref() == Some(tab_label.as_str())
    })
    .click_secondary();
    h.run_steps(3);
    assert!(
        h.query_all_by(|n| n.role() == egui::accesskit::Role::Button
            && n.label().as_deref() == Some("　 預覽"))
            .count()
            == 1,
        "menu shows the unified preview toggle"
    );
    // 點擊開啟此分頁的 Markdown 預覽，不改動開檔自動預覽設定
    h.get_by(|n| {
        n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("　 預覽")
    })
    .click();
    h.run_steps(4);
    assert!(
        !h.state().settings.auto_preview,
        "單次開啟預覽不得改寫開檔自動預覽設定"
    );
    assert!(
        h.state().tabs[h.state().active].md_preview.is_some(),
        "Markdown preview opens from the tab menu"
    );
    // 該分頁已開啟預覽：右鍵選單顯示 ✔ 預覽，再點一次關閉預覽
    h.get_by(|n| {
        n.role() == egui::accesskit::Role::Tab && n.label().as_deref() == Some(tab_label.as_str())
    })
    .click_secondary();
    h.run_steps(3);
    assert!(
        h.query_by_label_contains("✔ 預覽").is_some(),
        "分頁正在預覽時右鍵選單應顯示已勾選"
    );
    h.get_by(|n| {
        n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("✔ 預覽")
    })
    .click();
    h.run_steps(4);
    assert!(
        h.state().tabs[h.state().active].md_preview.is_none(),
        "再點一次應關閉 Markdown 預覽"
    );
    // 新開 .svg 分頁尚未預覽：項目顯示未勾選，點擊後開啟圖形預覽，再點關閉
    let svg = dir.join("pic.svg");
    std::fs::write(&svg, r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="40" height="20" fill="#336699"/></svg>"##).unwrap();
    h.state_mut().open_path(&svg);
    h.run_steps(3);
    let svg_label = h.state().doc().display_name();
    h.get_by(|n| {
        n.role() == egui::accesskit::Role::Tab && n.label().as_deref() == Some(svg_label.as_str())
    })
    .click_secondary();
    h.run_steps(3);
    assert!(
        h.query_by_label_contains("　 預覽").is_some(),
        "未預覽的新分頁不應顯示已勾選"
    );
    h.get_by(|n| {
        n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("　 預覽")
    })
    .click();
    h.run_steps(4);
    assert!(
        h.state().tabs[h.state().active].svg_preview.is_some(),
        "點擊應開啟 SVG 預覽"
    );
    h.get_by(|n| {
        n.role() == egui::accesskit::Role::Tab && n.label().as_deref() == Some(svg_label.as_str())
    })
    .click_secondary();
    h.run_steps(3);
    assert!(h.query_by_label_contains("✔ 預覽").is_some());
    h.get_by(|n| {
        n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("✔ 預覽")
    })
    .click();
    h.run_steps(4);
    assert!(!h.state().settings.auto_preview);
    assert!(
        h.state().tabs[h.state().active].svg_preview.is_none(),
        "再點一次應關閉圖形預覽"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 分頁右鍵選單的「開啟檔案所在資料夾」：已存檔的分頁可用，未存檔的分頁停用。
/// 不實際點擊該項，避免測試裡真的開啟檔案總管。
#[test]
fn test_tab_context_menu_open_folder_entry() {
    use egui_kittest::kittest::NodeT as _;
    let dir = std::env::temp_dir().join(format!("madedit-tab-folder-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("saved.txt");
    std::fs::write(&file, "x").unwrap();
    let mut h = harness();
    h.state_mut().open_path(&file);
    h.run_steps(3);
    let menu_item = |n: &egui_kittest::kittest::AccessKitNode<'_>| {
        n.role() == egui::accesskit::Role::Button
            && n.label().as_deref() == Some("　 開啟檔案所在資料夾(F)")
    };
    let open_tab_menu = |h: &mut Harness<'static, App>| {
        let label = h.state().doc().display_name();
        h.get_by(|n| {
            n.role() == egui::accesskit::Role::Tab && n.label().as_deref() == Some(label.as_str())
        })
        .click_secondary();
        h.run_steps(3);
    };
    // 已存檔：項目可用
    open_tab_menu(&mut h);
    let item = h.get_by(menu_item);
    assert!(
        !item.accesskit_node().is_disabled(),
        "the saved file's folder can be opened"
    );
    // 「複製完整路徑」緊接在「開啟資料夾」之後、在「預覽」之前，中間沒有其他項目。
    let folder = item.rect();
    let copy = h
        .get_by(|n| {
            n.role() == egui::accesskit::Role::Button
                && n.label().as_deref() == Some("　 複製完整路徑")
        })
        .rect();
    let preview = h
        .get_by(|n| {
            n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("　 預覽")
        })
        .rect();
    assert!(
        copy.top() > folder.bottom(),
        "複製完整路徑應在開啟資料夾之後：{folder:?} {copy:?}"
    );
    assert!(
        preview.top() > copy.bottom(),
        "複製完整路徑應在預覽之前：{copy:?} {preview:?}"
    );
    let between = h
        .query_all_by(|n| n.role() == egui::accesskit::Role::Button)
        .map(|n| n.rect())
        .filter(|r| r.top() > folder.bottom() && r.bottom() < copy.top())
        .count();
    assert_eq!(between, 0, "兩項之間不應夾著其他選單項目");
    // 關閉選單（按 Escape）
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    // 未存檔：項目存在但停用
    h.state_mut().new_document();
    h.run_steps(3);
    open_tab_menu(&mut h);
    let item = h.get_by(menu_item);
    assert!(
        item.accesskit_node().is_disabled(),
        "an untitled document has no folder to open"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 分頁右鍵「複製完整路徑」放進剪貼簿的是 Windows 習慣的寫法：canonicalize 產生的
/// `\\?\D:\…` 前綴會被去掉（Explorer、cmd 與使用者都不認得那種路徑）。
#[test]
fn test_tab_menu_copy_path_drops_the_verbatim_prefix() {
    let dir = std::env::temp_dir().join(format!("madedit-tab-copy-path-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("sample.txt");
    std::fs::write(&file, "x").unwrap();
    let mut h = harness();
    h.state_mut().open_path(&file);
    h.run_steps(3);
    let native = h
        .state()
        .doc()
        .path
        .clone()
        .expect("opened file has a path");
    let natural = crate::core::display_path(&native);
    // 模擬 Windows 上 canonicalize 產生的 verbatim 路徑（真實開檔流程會出現）。
    #[cfg(windows)]
    {
        h.state_mut().doc_mut().path = Some(std::path::PathBuf::from(format!(r"\\?\{}", natural)));
    }
    h.run_steps(2);
    let label = h.state().doc().display_name();
    h.get_by(|n| {
        n.role() == egui::accesskit::Role::Tab && n.label().as_deref() == Some(label.as_str())
    })
    .click_secondary();
    h.run_steps(3);
    h.get_by(|n| {
        n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("　 複製完整路徑")
    })
    .click();
    h.run_steps(1);
    let copied: Vec<String> = h
        .output()
        .platform_output
        .commands
        .iter()
        .filter_map(|c| match c {
            egui::OutputCommand::CopyText(text) => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(copied, [natural], "複製的應是 Windows 習慣的完整路徑");
    #[cfg(windows)]
    {
        assert!(
            !copied[0].starts_with(r"\\?\"),
            "不得殘留 \\\\?\\ 前綴：{}",
            copied[0]
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// 標題欄高度 = 選單自然高 × 1.5：選單列與視窗按鈕必須完整落在工具列之上，
/// 不能被工具列蓋住（面板保留高度不足時會出現這個問題）。
#[test]
fn test_title_bar_contents_stay_above_the_toolbar() {
    let mut h = harness();
    h.run_steps(3);
    let toolbar_top = h.get_by_label("復原").rect().top();
    let controls = [
        "檔案(F)",
        "檢視(V)",
        "說明(H)",
        #[cfg(windows)]
        "關閉",
        #[cfg(windows)]
        "最小化",
    ];
    for name in controls {
        let rect = h.get_by_label(name).rect();
        assert!(
            rect.bottom() < toolbar_top,
            "{name} 下緣 {:.1} 應在工具列 {:.1} 之上",
            rect.bottom(),
            toolbar_top
        );
    }
}

/// 點開一個選單後，滑鼠移到同一選單列的另一個選單應自動切換（Windows 自繪標題欄）。
#[test]
fn test_menu_bar_hover_switches_the_open_menu() {
    let mut h = harness();
    h.get_by_label("檢視(V)").click();
    h.run_steps(3);
    assert!(
        h.query_by_label_contains("顯示").is_some(),
        "檢視選單應已開啟"
    );
    assert!(
        h.query_by_label_contains("關於").is_none(),
        "說明選單此時不應存在"
    );
    let help = h.get_by_label("說明(H)").rect();
    h.event(Event::PointerMoved(help.center()));
    h.run_steps(4);
    assert!(
        h.query_by_label_contains("關於").is_some(),
        "懸停 說明(H) 應切換到說明選單"
    );
    assert!(
        h.query_by_label_contains("顯示").is_none(),
        "切換後檢視選單應已關閉"
    );
}

/// F5 運行 .ps1：powershell -File 執行，輸出串流到面板。
#[cfg(windows)]
#[test]
fn test_run_script_ps1_streams_output() {
    let dir = std::env::temp_dir().join(format!("madedit-run-ps1-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("sample.ps1");
    std::fs::write(&file, "Write-Output 'hello from ps1'\r\n").unwrap();

    let mut h = harness();
    h.state_mut().open_path(&file);
    h.run_steps(2);
    let (program, mut args) =
        super::runner::interpreter_for(".ps1").expect(".ps1 must map to an interpreter");
    args.push(file.display().to_string());
    let runner = &mut h.state_mut().runner;
    runner.show = true;
    assert!(
        runner
            .start_process(&program, &args, Some(dir.as_path()))
            .is_ok()
    );
    for _ in 0..200 {
        h.state_mut().runner.poll(&eframe::egui::Context::default());
        h.run_steps(1);
        if !h.state().runner.running {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    let lines = h.state_mut().runner.text.clone();
    assert!(
        lines.contains("hello from ps1"),
        "面板應顯示 ps1 輸出：{lines}"
    );
    assert_eq!(h.state_mut().runner.exit, Some(Ok(0)));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 文字／列塊／十六進位模式是同一組三選一：工具列上畫成一條分段控制，同一時間只有一個
/// 被選中，點另一個就切換模式（回歸：三個各自獨立、未選中的完全看不出是一組）。
#[test]
fn test_toolbar_edit_modes_are_one_three_way_choice() {
    use crate::core::model::EditMode;
    use eframe::egui::accesskit::{Role, Toggled};
    use egui_kittest::kittest::NodeT as _;
    const NAMES: [&str; 3] = ["文字模式", "列塊模式", "十六進位模式"];
    let mut h = harness();
    h.run_steps(2);
    let mut rects = Vec::new();
    let mut selected = Vec::new();
    for n in h.query_all_by(|n| {
        n.role() == Role::RadioButton && n.label().is_some_and(|l| NAMES.contains(&l.as_str()))
    }) {
        rects.push(n.rect());
        if n.accesskit_node().toggled() == Some(Toggled::True) {
            selected.extend(n.accesskit_node().label());
        }
    }
    assert_eq!(rects.len(), 3, "工具列應有三個模式選項");
    assert_eq!(selected, ["文字模式"], "預設只有文字模式被選中");
    // 三個選項必須緊鄰成組（同一列、彼此間距 1pt，分組間距 12pt），一看就知道是三選一。
    rects.sort_by(|a, b| a.left().total_cmp(&b.left()));
    for pair in rects.windows(2) {
        assert!(
            (pair[0].top() - pair[1].top()).abs() < 1.0,
            "模式選項必須在同一列：{rects:?}"
        );
        assert!(
            pair[1].left() - pair[0].right() <= 2.0,
            "模式選項之間應緊鄰：{rects:?}"
        );
    }
    // 分組間距：左邊的換行按鈕與模式組之間要有一般分組的距離。
    let neighbour = h
        .get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some("依欄數換行"))
        .rect();
    assert!(
        rects[0].left() - neighbour.right() >= 8.0,
        "模式組與左邊的換行按鈕之間應有分組間距"
    );
    // 切換：模式跟著變，選中狀態跟著移動。
    for (name, mode) in [
        ("列塊模式", EditMode::Column),
        ("十六進位模式", EditMode::Hex),
        ("文字模式", EditMode::Text),
    ] {
        h.get_by(|n| n.role() == Role::RadioButton && n.label().as_deref() == Some(name))
            .click();
        h.run_steps(2);
        assert_eq!(h.state().doc().mode, mode, "點 {name} 應切換到 {mode:?}");
        let toggled: Vec<String> = h
            .query_all_by(|n| n.role() == Role::RadioButton && n.toggled() == Some(Toggled::True))
            .filter_map(|n| n.accesskit_node().label())
            .collect();
        assert_eq!(toggled, [name], "點 {name} 後只有它被選中");
    }
    // 鍵盤也要能用：移到選項上按空白鍵等於點它（原本的一般按鈕支援）。
    h.get_by(|n| n.role() == Role::RadioButton && n.label().as_deref() == Some("列塊模式"))
        .focus();
    h.run_steps(1);
    h.key_press(Key::Space);
    h.run_steps(2);
    assert_eq!(
        h.state().doc().mode,
        EditMode::Column,
        "選項取得焦點後按空白鍵應切換模式"
    );
}

#[cfg(windows)]
#[test]
fn selection_runs_in_source_folder_and_drains_both_pipes() {
    use crate::core::editor::{Selection, TextPosition};
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("selection.cmd");
    std::fs::write(dir.path().join("relative.txt"), "relative-output\r\n").unwrap();
    std::fs::write(
        &file,
        "@type relative.txt\r\n@echo final-error 1>&2\r\n@exit /b 7\r\n@echo outside-selection\r\n",
    )
    .unwrap();
    let mut h = harness();
    h.state_mut().open_path(&file);
    h.state_mut().doc_mut().editor.selection =
        Selection::new(TextPosition::new(0, 0), TextPosition::new(3, 0));
    h.state_mut().run_script();
    h.state_mut().run_script();
    let ctx = egui::Context::default();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while h.state().runner.running && std::time::Instant::now() < deadline {
        h.state_mut().runner.poll(&ctx);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let runner = &h.state().runner;
    assert_eq!(runner.exit, Some(Ok(7)));
    assert!(runner.lines.iter().any(|line| line == "relative-output"));
    assert!(
        runner
            .lines
            .iter()
            .any(|line| line.trim_end() == "final-error")
    );
    assert!(!runner.stopped);
}

/// doc.path 帶 `\\?\` verbatim 前綴（canonicalize 產生）時，run_script 會先清掉前綴：
/// cmd 不認得 verbatim 路徑，否則 `cd /d "%~dp0"` 會報「系統找不到指定的路徑」。
#[cfg(windows)]
#[test]
fn test_run_script_strips_verbatim_path_prefix() {
    let dir = std::env::temp_dir().join(format!("madedit-run-verbatim-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("show-cwd.bat");
    std::fs::write(&file, "@echo off\r\necho %CD%\r\necho %~dp0\r\n").unwrap();

    let mut h = harness();
    h.state_mut().open_path(&file);
    h.run_steps(2);
    // 模擬 canonicalize 產生的 verbatim 路徑（真實開檔流程會出現）
    let verbatim = std::path::PathBuf::from(format!(r"\\?\{}", file.display()));
    h.state_mut().doc_mut().path = Some(verbatim);
    h.run_steps(2);
    h.state_mut().pending.push(C::RunScript);
    for _ in 0..200 {
        h.state_mut().runner.poll(&eframe::egui::Context::default());
        h.run_steps(1);
        if !h.state().runner.running {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let lines = h.state_mut().runner.text.clone();
    let dir_norm = dir.to_string_lossy().trim_end_matches('\\').to_lowercase();
    assert!(
        lines.to_lowercase().contains(&dir_norm),
        "verbatim prefix must be stripped so cmd finds the path: {lines}"
    );
    assert!(!lines.contains("找不到指定的路徑"), "{lines}");
    assert_eq!(h.state_mut().runner.exit, Some(Ok(0)));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 停止按鈕不得死鎖：殺樹後 poll 應在短時間內收尾（回歸：等待執行緒持鎖 wait 造成 UI 卡死）。
#[cfg(windows)]
#[test]
fn test_stop_kills_running_process_without_blocking() {
    use std::time::{Duration, Instant};
    let mut h = harness();
    {
        let runner = &mut h.state_mut().runner;
        runner.show = true;
        assert!(
            runner
                .start_process(
                    "cmd",
                    &[
                        "/C".into(),
                        "ping".into(),
                        "-n".into(),
                        "30".into(),
                        "127.0.0.1".into()
                    ],
                    None
                )
                .is_ok()
        );
    }
    h.run_steps(2);
    assert!(h.state().runner.running);
    let start = Instant::now();
    h.state_mut().runner.stop();
    // stop() 本身不得阻塞；poll 在殺樹後迅速收尾
    for _ in 0..150 {
        h.state_mut().runner.poll(&eframe::egui::Context::default());
        h.run_steps(1);
        if !h.state().runner.running {
            break;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    let state = h.state();
    assert!(!state.runner.running, "the process must stop quickly");
    assert!(state.runner.stopped);
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "stop must not deadlock"
    );
    assert!(state.runner.exit.is_some());
}

/// 串流輸出必須在程序仍在執行時就顯示（不能等結束才一次補上）。
#[cfg(windows)]
#[test]
fn test_run_script_streams_output_before_exit() {
    use std::time::Duration;
    let mut h = harness();
    h.state_mut().runner.show = true;
    assert!(
        h.state_mut()
            .runner
            .start_process(
                "cmd",
                &["/C".into(), "echo ready & ping -n 30 127.0.0.1".into()],
                None
            )
            .is_ok()
    );
    let mut streamed_while_running = false;
    for _ in 0..200 {
        h.state_mut().runner.poll(&eframe::egui::Context::default());
        let state = h.state();
        if state.runner.text.contains("ready") {
            // ping 還在跑：輸出必須已經到手，而不是等 Done 才補
            streamed_while_running = state.runner.running;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    h.state_mut().runner.stop();
    for _ in 0..150 {
        h.state_mut().runner.poll(&eframe::egui::Context::default());
        if !h.state().runner.running {
            break;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    assert!(
        streamed_while_running,
        "output must appear while the process is still running"
    );
    assert!(
        !h.state().runner.running,
        "the process must stop after stop()"
    );
}

/// Start a long-running script process (`long_job.nut`); `start_process` sets
/// `running` synchronously, so the runner is ready once this returns.
fn start_long_running_script(h: &mut Harness<'static, App>) {
    let runner = &mut h.state_mut().runner;
    runner.show = true;
    runner.script_path = Some(std::path::PathBuf::from("/batch/long_job.nut"));
    #[cfg(windows)]
    let (program, args) = (
        "cmd",
        vec![
            "/C".to_string(),
            "ping".to_string(),
            "-n".to_string(),
            "30".to_string(),
            "127.0.0.1".to_string(),
        ],
    );
    #[cfg(not(windows))]
    let (program, args) = ("sleep", vec!["30".to_string()]);
    assert!(runner.start_process(program, &args, None).is_ok());
    assert!(h.state().runner.running, "the script must be running");
}

/// Wait for the runner to finish after a stop (the kill tree is asynchronous).
/// Up to about 15s: taskkill is slow while the full parallel test suite runs.
fn wait_runner_stopped(h: &mut Harness<'static, App>) {
    use std::time::Duration;
    for _ in 0..500 {
        h.state_mut().runner.poll(&eframe::egui::Context::default());
        if !h.state().runner.running {
            break;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    assert!(!h.state().runner.running, "the script must have stopped");
}

/// Quitting with a script still running: ask first (Cancel is the default),
/// and only the explicit confirmation stops the script and closes.
#[test]
fn test_closing_while_script_running_asks_before_stopping() {
    let mut h = harness();
    start_long_running_script(&mut h);
    let ids: Vec<u64> = h.state().tabs.iter().map(|t| t.doc.id).collect();
    h.state_mut().request_close(ids.clone(), true);
    h.run_steps(3);
    // The confirmation appears, the window stays open, the script keeps running.
    assert!(
        h.query_by_label_contains("腳本仍在執行").is_some(),
        "the stop-script confirmation must appear"
    );
    assert!(
        h.query_all_by(|n| n.role() == egui::accesskit::Role::Button
            && n.label().as_deref() == Some("停止腳本並關閉"))
            .next()
            .is_some(),
        "the destructive button must be present"
    );
    assert!(
        h.query_all_by_label_contains("long_job.nut")
            .next()
            .is_some(),
        "the dialog must name the running script"
    );
    assert!(!h.state().allow_close, "the window must not close yet");
    assert!(h.state().runner.running, "the script must keep running");
    // Cancel: the dialog goes away, the script keeps running.
    click_button(&mut h, "取消");
    h.run_steps(3);
    assert!(h.state().confirm.is_none());
    assert!(!h.state().allow_close);
    assert!(h.state().runner.running);
    // Trigger quit again, this time confirm the stop.
    h.state_mut().request_close(ids, true);
    h.run_steps(3);
    click_button(&mut h, "停止腳本並關閉");
    h.run_steps(3);
    assert!(h.state().allow_close, "the close flow must finish");
    wait_runner_stopped(&mut h);
}

/// Quitting through the real exit command raises the same confirmation.
#[test]
fn test_exit_command_asks_while_script_running() {
    let mut h = harness();
    start_long_running_script(&mut h);
    h.state_mut().pending.push(C::Exit);
    h.run_steps(3);
    assert!(matches!(
        h.state().confirm,
        Some(Confirm::StopScript { .. })
    ));
    assert!(!h.state().allow_close);
    assert!(h.state().runner.running);
    // Cleanup: stop the leftover process.
    click_button(&mut h, "取消");
    h.state_mut().runner.stop();
    wait_runner_stopped(&mut h);
}

/// Enter and Escape both cancel: the destructive action is never the Enter
/// default, and the key must not reach the editor or the script input row.
#[test]
fn test_stop_script_confirm_enter_and_escape_both_cancel() {
    let mut h = harness();
    type_text(&mut h, "keep");
    start_long_running_script(&mut h);
    let ids: Vec<u64> = h.state().tabs.iter().map(|t| t.doc.id).collect();
    h.state_mut().request_close(ids.clone(), true);
    h.run_steps(3);
    assert!(h.query_by_label_contains("腳本仍在執行").is_some());
    // A draft the user has typed in the script input row must survive Cancel.
    h.state_mut().runner.input = "draft".into();
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert!(h.state().confirm.is_none(), "Enter must cancel");
    assert!(h.state().runner.running);
    assert!(!h.state().allow_close);
    assert_eq!(text(&mut h), "keep", "Enter must not reach the editor");
    assert_eq!(
        h.state().runner.input,
        "draft",
        "Enter must not submit the script input row"
    );
    assert!(
        !h.state().runner.lines.iter().any(|l| l.starts_with("> ")),
        "no line was submitted to the script: {:?}",
        h.state().runner.lines
    );
    h.state_mut().request_close(ids, true);
    h.run_steps(3);
    assert!(h.query_by_label_contains("腳本仍在執行").is_some());
    h.state_mut().runner.input = "draft".into();
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(h.state().confirm.is_none(), "Escape must cancel");
    assert!(h.state().runner.running);
    assert!(!h.state().allow_close);
    assert_eq!(h.state().runner.input, "draft");
    assert!(
        !h.state().runner.lines.iter().any(|l| l.starts_with("> ")),
        "no line was submitted to the script: {:?}",
        h.state().runner.lines
    );
    // Cleanup: stop the leftover process.
    h.state_mut().runner.stop();
    wait_runner_stopped(&mut h);
}

/// Quitting without a running script shows no script confirmation (behavior
/// unchanged).
#[test]
fn test_closing_without_running_script_does_not_prompt() {
    let mut h = harness();
    let ids: Vec<u64> = h.state().tabs.iter().map(|t| t.doc.id).collect();
    h.state_mut().request_close(ids, true);
    h.run_steps(3);
    assert!(h.state().confirm.is_none());
    assert!(h.query_by_label_contains("腳本仍在執行").is_none());
    assert!(h.state().allow_close);
}

/// A dirty document plus a running script: after confirming the stop, the
/// unsaved-document prompt still appears (it must not be bypassed).
#[test]
fn test_stop_script_confirm_keeps_unsaved_document_prompt() {
    let p = std::env::temp_dir().join(format!("madedit_ui_stop_script_{}.txt", std::process::id()));
    std::fs::write(&p, "old").unwrap();
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size([1000.0, 700.0])
        .build_eframe(|cc| App::with_settings(cc, vec![p.clone()], None, quiet_settings(), None));
    h.state_mut().settings.ui_language = crate::core::settings::UiLanguage::ZhTw;
    h.run_steps(3);
    h.state_mut().doc_mut().replace_all_text("edited");
    start_long_running_script(&mut h);
    let ids: Vec<u64> = h.state().tabs.iter().map(|t| t.doc.id).collect();
    h.state_mut().request_close(ids, true);
    h.run_steps(3);
    assert!(matches!(
        h.state().confirm,
        Some(Confirm::StopScript { .. })
    ));
    click_button(&mut h, "停止腳本並關閉");
    h.run_steps(3);
    // The unsaved-document confirmation must follow.
    assert!(matches!(h.state().confirm, Some(Confirm::Close { .. })));
    assert!(
        h.query_all_by_label_contains("尚未儲存").next().is_some(),
        "the unsaved-document prompt must still appear"
    );
    assert!(!h.state().allow_close);
    // Cleanup: cancel the close, stop the leftover process.
    click_button(&mut h, "取消");
    h.run_steps(2);
    assert!(h.state().confirm.is_none());
    wait_runner_stopped(&mut h);
    let _ = std::fs::remove_file(&p);
}

/// Closing tabs only (`exit == false`) never asks about the running script.
#[test]
fn test_closing_single_tab_while_script_running_does_not_prompt() {
    let mut h = harness();
    start_long_running_script(&mut h);
    let id = h.state().tabs[h.state().active].doc.id;
    h.state_mut().request_close(vec![id], false);
    h.run_steps(3);
    assert!(
        !matches!(h.state().confirm, Some(Confirm::StopScript { .. })),
        "closing a tab must not ask to stop the script"
    );
    assert!(h.state().confirm.is_none());
    assert!(h.state().runner.running);
    h.state_mut().runner.stop();
    wait_runner_stopped(&mut h);
}

/// A repeated quit request while the confirmation is open must be ignored:
/// the same dialog stays, the script keeps running, the window stays open.
#[test]
fn test_repeated_close_request_waits_for_the_open_confirmation() {
    let mut h = harness();
    start_long_running_script(&mut h);
    let ids: Vec<u64> = h.state().tabs.iter().map(|t| t.doc.id).collect();
    h.state_mut().request_close(ids, true);
    h.run_steps(3);
    assert!(matches!(
        h.state().confirm,
        Some(Confirm::StopScript { .. })
    ));
    // Second close request while the dialog is open.
    h.state_mut().request_close(Vec::new(), true);
    h.run_steps(3);
    assert!(matches!(
        h.state().confirm,
        Some(Confirm::StopScript { .. })
    ));
    assert!(!h.state().allow_close);
    assert!(h.state().runner.running);
    // Even after the script finishes on its own, the open dialog must be
    // answered first: a further close request still does not close.
    h.state_mut().runner.running = false;
    h.state_mut().request_close(Vec::new(), true);
    h.run_steps(3);
    assert!(matches!(
        h.state().confirm,
        Some(Confirm::StopScript { .. })
    ));
    assert!(!h.state().allow_close);
    h.state_mut().runner.stop();
    wait_runner_stopped(&mut h);
}

/// A close request must not displace another open confirmation, even while a
/// script is running.
#[test]
fn test_close_request_keeps_another_open_confirmation() {
    let mut h = harness();
    start_long_running_script(&mut h);
    h.state_mut().confirm = Some(Confirm::Message {
        title: "t".into(),
        text: "body".into(),
    });
    h.run_steps(2);
    h.state_mut().request_close(Vec::new(), true);
    h.run_steps(3);
    assert!(matches!(h.state().confirm, Some(Confirm::Message { .. })));
    assert!(!h.state().allow_close);
    assert!(h.state().runner.running);
    h.state_mut().confirm = None;
    h.state_mut().runner.stop();
    wait_runner_stopped(&mut h);
}

/// A window-close request is intercepted in `App::logic`, so it still asks
/// before closing (this is also the minimized-window path).
#[test]
fn test_native_close_request_while_script_running_asks_first() {
    let mut h = harness();
    start_long_running_script(&mut h);
    // Simulate the OS close request the way it arrives in `RawInput`.
    let info = h
        .input_mut()
        .viewports
        .get_mut(&egui::ViewportId::ROOT)
        .expect("the root viewport info exists");
    info.events.push(egui::ViewportEvent::Close);
    h.step();
    // The close is cancelled and the window is brought back for the dialog.
    let commands = &h
        .output()
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .expect("the root viewport output exists")
        .commands;
    assert!(
        commands.contains(&egui::ViewportCommand::CancelClose),
        "the close must be cancelled: {commands:?}"
    );
    assert!(
        commands.contains(&egui::ViewportCommand::Minimized(false)),
        "the window must be restored: {commands:?}"
    );
    assert!(
        commands.contains(&egui::ViewportCommand::Focus),
        "the window must be focused: {commands:?}"
    );
    h.run_steps(2);
    assert!(matches!(
        h.state().confirm,
        Some(Confirm::StopScript { .. })
    ));
    assert!(!h.state().allow_close, "the window must not close yet");
    assert!(h.state().runner.running);
    // Cleanup: cancel, then stop the leftover process.
    click_button(&mut h, "取消");
    h.state_mut().runner.stop();
    wait_runner_stopped(&mut h);
}

/// 關閉代碼折疊時命令只提示、不改變顯示。
#[test]
fn test_code_folding_disabled_command_does_nothing() {
    let dir = std::env::temp_dir().join(format!("madedit-fold-off-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("plain.nut");
    std::fs::write(&file, "func a() {\n}\n").unwrap();
    let mut h = harness();
    assert!(!h.state().settings.code_folding);
    h.state_mut().open_path(&file);
    h.run_steps(3);
    let lines = h.state().doc().editor.lines.len();
    let rows = {
        let state = h.state();
        state.tabs[state.active].view.row_count(&state.doc().editor)
    };
    assert_eq!(rows, lines, "folding off keeps one row per line");
    h.state_mut().pending.push(C::FoldAll);
    h.run_steps(3);
    assert!(!h.state().tabs[h.state().active].view.has_folds());
    assert!(h.query_by_label_contains("代碼折疊已停用").is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 雙擊收藏群組「取代開啟」：未存檔修改先經儲存確認，流程結束後僅開啟群組檔案。
#[test]
fn test_open_group_replaces_open_tabs_and_asks_to_save_dirty_ones() {
    let dir = std::env::temp_dir().join(format!("madedit-open-group-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dirty = dir.join("dirty.txt");
    let keeper = dir.join("keeper.txt");
    let g1 = dir.join("g1.txt");
    let g2 = dir.join("g2.txt");
    std::fs::write(&dirty, "old").unwrap();
    std::fs::write(&keeper, "keep").unwrap();
    std::fs::write(&g1, "group one").unwrap();
    std::fs::write(&g2, "group two").unwrap();

    let mut h = harness();
    h.state_mut().settings.show_file_view = true;
    h.state_mut().open_path(&dirty);
    // 製造未存檔修改
    h.state_mut().doc_mut().replace_all_text("edited");
    h.state_mut().open_path(&keeper);
    h.run_steps(3);
    // 收藏群組包含 g1、g2
    let mut group = FavoriteGroup::new("工作");
    group.items.push(FavoriteItem::new(g1.clone()));
    group.items.push(FavoriteItem::new(g2.clone()));
    h.state_mut().settings.favorites.push(group);
    h.run_steps(2);

    let open_ids =
        |h: &Harness<'static, App>| h.state().tabs.iter().map(|t| t.doc.id).collect::<Vec<_>>();
    let before = open_ids(&h);
    assert_eq!(before.len(), 2);

    // 觸發取代開啟：出現儲存確認（dirty 分頁）
    h.state_mut().pending_open_group = Some(0);
    h.state_mut().request_close(before.clone(), false);
    h.run_steps(3);
    assert!(
        h.query_by_label_contains("已修改").is_some(),
        "the dirty tab must ask to save"
    );

    // 選擇「儲存」
    h.get_by(|n| n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("儲存"))
        .click();
    h.run_steps(6);
    let state = h.state();
    assert!(state.confirm.is_none(), "the close flow is finished");
    assert_eq!(state.tabs.len(), 2, "only the group files remain open");
    let names: Vec<String> = state.tabs.iter().map(|t| t.doc.display_name()).collect();
    assert!(
        names.contains(&"g1.txt".to_string()) && names.contains(&"g2.txt".to_string()),
        "{names:?}"
    );
    let saved = std::fs::read_to_string(&dirty).unwrap();
    assert_eq!(
        saved, "edited",
        "the dirty file was saved through the existing flow"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 重新命名只改顯示名稱：群組名稱不可空白，檔案項目的空白名稱恢復預設顯示。
#[test]
fn test_favorite_rename_keeps_group_names_non_blank() {
    let mut h = harness();
    h.state_mut()
        .settings
        .favorites
        .push(FavoriteGroup::new("舊群組"));
    h.state_mut().settings.favorites[0]
        .items
        .push(FavoriteItem::new(std::path::PathBuf::from("/work/a.txt")));
    h.state_mut()
        .apply_favorite_name(FavTarget::Group(0), "新群組");
    assert_eq!(h.state().settings.favorites[0].name, "新群組");
    h.state_mut()
        .apply_favorite_name(FavTarget::Group(0), "   ");
    assert_eq!(
        h.state().settings.favorites[0].name,
        "新群組",
        "空白群組名稱必須被忽略"
    );
    h.state_mut()
        .apply_favorite_name(FavTarget::Item(0, 0), " 報價單 ");
    assert_eq!(
        h.state().settings.favorites[0].items[0].label(true),
        "報價單"
    );
    h.state_mut().apply_favorite_name(FavTarget::Item(0, 0), "");
    assert_eq!(
        h.state().settings.favorites[0].items[0].label(true),
        "a.txt"
    );
}

/// 右鍵不應清掉選取（Windows 習慣）：點右鍵後選取範圍仍在，選單同時開出來。
#[test]
fn test_output_panel_right_click_keeps_selection() {
    use egui_kittest::kittest::NodeT as _;
    let mut h = harness();
    {
        let runner = &mut h.state_mut().runner;
        runner.show = true;
        runner.text = "hello\nworld\nthird".into();
        runner.lines = vec!["hello".into(), "world".into(), "third".into()];
        runner.exit = Some(Ok(0));
    }
    h.run_steps(3);
    let is_text_box = |n: &egui_kittest::kittest::AccessKitNode<'_>| {
        n.role() == egui::accesskit::Role::MultilineTextInput
    };
    // 目前的自動化選取範圍（起點／終點字元索引）
    let selection = |h: &Harness<'static, App>| {
        h.get_by(is_text_box)
            .accesskit_node()
            .raw_text_selection()
            .map(|s| (s.anchor.character_index, s.focus.character_index))
    };
    let rect = h.get_by(is_text_box).rect();
    let inside = egui::pos2(rect.left() + 30.0, rect.center().y);
    let click = |h: &mut Harness<'static, App>, button, pos| {
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        h.run_steps(2);
    };
    // 主鍵點一下取得焦點，Ctrl+A 全選
    click(&mut h, egui::PointerButton::Primary, inside);
    for pressed in [true, false] {
        h.event(egui::Event::Key {
            key: Key::A,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        });
    }
    h.run_steps(2);
    let before = selection(&h).expect("ctrl+A sets a selection");
    assert_ne!(
        before.0, before.1,
        "ctrl+A must select all text: {before:?}"
    );
    // 右鍵：選單要開，選取不能消失
    click(&mut h, egui::PointerButton::Secondary, inside);
    assert!(
        h.query_all_by(|n| n.label().is_some_and(|l| l.contains("全選")))
            .next()
            .is_some(),
        "right click opens the menu"
    );
    let after = selection(&h).expect("the selection survives the right click");
    assert_ne!(
        after.0, after.1,
        "right click must keep the selection: {after:?}"
    );
    assert_eq!(after, before, "the kept selection is the same range");
}

/// 右鍵「按住」期間選取就要保留（不能按下取消、放開才又選中造成閃爍）。
#[test]
fn test_output_panel_right_press_alone_keeps_selection() {
    use egui_kittest::kittest::NodeT as _;
    let mut h = harness();
    {
        let runner = &mut h.state_mut().runner;
        runner.show = true;
        runner.text = "hello\nworld\nthird".into();
        runner.lines = vec!["hello".into(), "world".into(), "third".into()];
        runner.exit = Some(Ok(0));
    }
    h.run_steps(3);
    let is_text_box = |n: &egui_kittest::kittest::AccessKitNode<'_>| {
        n.role() == egui::accesskit::Role::MultilineTextInput
    };
    let selection = |h: &Harness<'static, App>| {
        h.get_by(is_text_box)
            .accesskit_node()
            .raw_text_selection()
            .map(|s| (s.anchor.character_index, s.focus.character_index))
    };
    let rect = h.get_by(is_text_box).rect();
    let inside = egui::pos2(rect.left() + 30.0, rect.center().y);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: inside,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    for pressed in [true, false] {
        h.event(egui::Event::Key {
            key: Key::A,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        });
    }
    h.run_steps(3);
    let before = selection(&h).expect("ctrl+A sets a selection");
    assert_ne!(
        before.0, before.1,
        "ctrl+A must select all text: {before:?}"
    );
    // 只按下右鍵，先不放開
    h.event(egui::Event::PointerButton {
        pos: inside,
        button: egui::PointerButton::Secondary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.run_steps(2);
    assert_eq!(
        selection(&h).expect("selection still there while the button is held"),
        before,
        "the right press alone must keep the selection"
    );
    h.event(egui::Event::PointerButton {
        pos: inside,
        button: egui::PointerButton::Secondary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run_steps(2);
    assert_eq!(
        selection(&h).expect("selection still there after release"),
        before,
        "the release keeps the same range"
    );
}

/// 按住右鍵超過 egui 的 click 時限（0.8 秒）再放開，選單仍要彈出來，選取也仍在。
#[test]
fn test_output_panel_long_right_press_still_opens_menu() {
    let mut h = harness();
    {
        let runner = &mut h.state_mut().runner;
        runner.show = true;
        runner.text = "hello\nworld\nthird".into();
        runner.lines = vec!["hello".into(), "world".into(), "third".into()];
        runner.exit = Some(Ok(0));
    }
    h.run_steps(3);
    let is_text_box = |n: &egui_kittest::kittest::AccessKitNode<'_>| {
        n.role() == egui::accesskit::Role::MultilineTextInput
    };
    let rect = h.get_by(is_text_box).rect();
    let inside = egui::pos2(rect.left() + 30.0, rect.center().y);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: inside,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    for pressed in [true, false] {
        h.event(egui::Event::Key {
            key: Key::A,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        });
    }
    h.run_steps(3);
    // 按住右鍵約 2 秒（每步約 1/60 秒），遠超過 egui 的 0.8 秒 click 上限
    h.event(egui::Event::PointerButton {
        pos: inside,
        button: egui::PointerButton::Secondary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.run_steps(120);
    h.event(egui::Event::PointerButton {
        pos: inside,
        button: egui::PointerButton::Secondary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run_steps(3);
    assert!(
        h.query_all_by(|n| n.label().is_some_and(|l| l.contains("全選")))
            .next()
            .is_some(),
        "a long right press must still open the menu"
    );
}

/// 右鍵選單的「輸出到檔案」勾選項：點一下開啟（狀態列回報路徑、檔案收得到輸出），
/// 再點一下關閉；狀態存在 runner（不進 settings，重開程式回到預設關閉）。
#[test]
fn test_output_panel_log_to_file_toggle() {
    let dir = std::env::temp_dir().join(format!("madedit-panel-log-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let log = dir.join("result.log");
    let mut h = harness();
    h.state_mut().runner.log_path = Some(log.clone());
    {
        let runner = &mut h.state_mut().runner;
        runner.show = true;
        runner.text = "hello".into();
        runner.lines = vec!["hello".into()];
        runner.exit = Some(Ok(0));
    }
    h.run_steps(3);
    let output_rect = h
        .get_by(|n| n.role() == egui::accesskit::Role::MultilineTextInput)
        .rect();
    let open_menu = |h: &mut Harness<'static, App>| {
        let pos = egui::pos2(output_rect.left() + 30.0, output_rect.center().y);
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        h.run_steps(3);
    };
    let log_item = |checked: bool| {
        let label = if checked {
            "✔ 輸出到檔案（腳本同名.result）"
        } else {
            "　 輸出到檔案（腳本同名.result）"
        };
        move |n: &egui_kittest::kittest::AccessKitNode<'_>| {
            n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some(label)
        }
    };
    // 未勾選 → 點一下開啟
    open_menu(&mut h);
    assert!(
        h.query_all_by(log_item(false)).next().is_some(),
        "the log item starts unchecked"
    );
    h.get_by(log_item(false)).click();
    h.run_steps(3);
    assert!(h.state().runner.log_enabled, "the toggle enables logging");
    assert!(
        h.state()
            .status
            .as_ref()
            .is_some_and(|(m, _)| m.contains("result.log")),
        "the status bar reports the log path"
    );
    h.state_mut().runner.push_line("logged line".into());
    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        "hello\nlogged line\n",
        "enabling syncs the file with the panel's current output, then appends"
    );
    // 再點一下關閉
    open_menu(&mut h);
    assert!(
        h.query_all_by(log_item(true)).next().is_some(),
        "the item shows checked while enabled"
    );
    h.get_by(log_item(true)).click();
    h.run_steps(3);
    assert!(!h.state().runner.log_enabled, "the toggle disables logging");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Options > General 的「介面字型」可從下拉選單挑選，確定後寫回設定（編輯區字型不變）。
#[test]
fn test_options_ui_font_row_sets_interface_font_only() {
    use eframe::egui::accesskit::Role;
    let mut h = harness();
    let editor_font = h.state().settings.font_family.clone();
    // The first listed family may be one the app cannot load (a Type 1 font such as
    // Bitstream Charter on Linux), and picking it would change nothing
    let ui_font = h
        .state_mut()
        .fonts
        .first_loadable_family()
        .expect("a loadable system font");
    h.state_mut().pending.push(C::Options);
    h.run_steps(3);
    // 一般頁的外觀區有「介面字型」一列，預設顯示自動
    let row = |h: &Harness<'static, App>| {
        h.query_by(|n| n.role() == Role::Label && n.value().as_deref() == Some("介面字型"))
            .is_some()
    };
    assert!(row(&h), "the General page shows an interface font row");
    let combo = |h: &Harness<'static, App>| {
        h.query_by(|n| n.role() == Role::ComboBox && n.value().as_deref() == Some("自動（預設）"))
            .is_some()
    };
    assert!(combo(&h), "it defaults to automatic");
    h.get_by(|n| n.role() == Role::ComboBox && n.value().as_deref() == Some("自動（預設）"))
        .click();
    h.run_steps(3);
    h.get_by(|n| n.label().as_deref() == Some(ui_font.as_str()))
        .click();
    h.run_steps(3);
    assert_eq!(h.state().fonts.ui_family, ui_font);
    assert!(h.state().settings.ui_font_family.is_empty());
    h.get_by_label("確定").click();
    h.run_steps(3);
    assert_eq!(
        h.state().settings.ui_font_family,
        ui_font,
        "the picked interface font is saved"
    );
    assert_eq!(
        h.state().settings.font_family,
        editor_font,
        "the editor font is untouched"
    );
}

#[test]
fn test_options_previews_editor_family_until_cancelled() {
    use egui::accesskit::Role;
    let mut h = harness();
    let editor = h.state().fonts.editor_family.clone();
    // The first listed family may be one the app cannot load (a Type 1 font such as
    // Bitstream Charter on Linux), and picking it would change nothing
    let family = h
        .state_mut()
        .fonts
        .first_loadable_family()
        .expect("a loadable system font");
    h.state_mut().pending.push(C::Options);
    h.run_steps(3);
    h.get_by(|n| {
        n.role() == Role::ComboBox && n.value().is_some_and(|value| value.contains(&editor))
    })
    .click();
    h.run_steps(3);
    h.get_by_label(&family).click();
    h.run_steps(3);
    assert_eq!(h.state().fonts.editor_family, family);
    assert!(h.state().settings.font_family.is_empty());
    h.get_by_label("取消").click();
    h.run_steps(3);
    assert_eq!(h.state().fonts.editor_family, editor);
    assert!(h.state().settings.font_family.is_empty());
}

#[test]
fn test_options_applies_interface_and_editor_font_sizes_independently() {
    use egui::{TextStyle, Theme, accesskit::Role};
    let mut h = harness();
    h.state_mut().pending.push(C::Options);
    h.run_steps(3);
    h.get_by_role_and_label(Role::SpinButton, "介面字型大小")
        .set_value_accesskit(17.0);
    h.run_steps(2);
    h.get_by_role_and_label(Role::SpinButton, "編輯區字型大小")
        .set_value_accesskit(22.0);
    h.run_steps(2);
    assert_eq!(h.state().settings.ui_font_size, 13.0);
    assert_eq!(h.state().settings.font_size, 16.0);
    assert_eq!(h.state().editor_font_size(), 22.0);
    assert_eq!(
        h.ctx.style_of(Theme::Light).text_styles[&TextStyle::Body].size,
        17.0
    );
    h.get_by_label("套用").click();
    h.run_steps(3);
    assert_eq!(h.state().settings.ui_font_size, 17.0);
    assert_eq!(h.state().settings.font_size, 22.0);
    for theme in [Theme::Light, Theme::Dark] {
        assert_eq!(
            h.ctx.style_of(theme).text_styles[&TextStyle::Body].size,
            17.0
        );
    }
    h.get_by_role_and_label(Role::Button, "重設介面字型大小")
        .click();
    h.run_steps(3);
    assert_eq!(
        h.ctx.style_of(Theme::Light).text_styles[&TextStyle::Body].size,
        13.0
    );
    assert_eq!(h.state().editor_font_size(), 22.0);
    h.get_by_role_and_label(Role::Button, "重設編輯區字型大小")
        .click();
    h.run_steps(3);
    assert_eq!(h.state().editor_font_size(), 16.0);
    assert_eq!(h.state().settings.ui_font_size, 17.0);
    assert_eq!(h.state().settings.font_size, 22.0);
    h.get_by_label("取消").click();
    h.run_steps(3);
    assert_eq!(h.state().editor_font_size(), 22.0);
    assert_eq!(
        h.ctx.style_of(Theme::Light).text_styles[&TextStyle::Body].size,
        17.0
    );
}

#[test]
fn test_theme_editor_follows_plasma_with_apply_and_cancel() {
    use crate::core::settings::{ThemeChoice, ThemeColors};
    use egui::{Color32, Theme, accesskit::Role};
    let mut h = harness();
    h.state_mut().settings.theme = ThemeChoice::Light;
    h.state_mut().settings.theme_preset = "Ocean".into();
    let palette = ThemeColors {
        panel: Some([32, 35, 38]),
        control: Some([41, 44, 48]),
        focus_outline: Some([61, 174, 233]),
        hover_outline: Some([90, 120, 180]),
        ..Default::default()
    };
    h.state_mut().plasma_palette = Some((true, palette));
    let label = "使用 KDE Plasma 色彩配置";

    for button in ["取消", "套用"] {
        h.state_mut().pending.push(C::EditTheme);
        h.run_steps(3);
        h.get_by_role_and_label(Role::Switch, label).click();
        h.run_steps(3);
        assert_eq!(h.state().appearance_choice(), ThemeChoice::Dark);
        let visuals = &h.ctx.style_of(Theme::Dark).visuals;
        assert_eq!(visuals.panel_fill, Color32::from_rgb(32, 35, 38));
        assert_eq!(
            visuals.widgets.inactive.bg_fill,
            Color32::from_rgb(41, 44, 48)
        );
        assert_eq!(
            visuals.text_cursor.stroke.color,
            Color32::from_rgb(61, 174, 233)
        );
        assert_eq!(
            visuals.widgets.hovered.bg_stroke.color,
            Color32::from_rgb(90, 120, 180)
        );
        assert!(!h.state().settings.use_plasma_colors);
        h.get_by_label(button).click();
        h.run_steps(3);
    }
    assert!(h.state().settings.use_plasma_colors);
    assert_eq!(h.state().settings.theme, ThemeChoice::Light);
    assert_eq!(h.state().settings.theme_preset, "Ocean");

    h.state_mut().plasma_palette = Some((false, palette));
    h.run_steps(3);
    assert_eq!(h.state().appearance_choice(), ThemeChoice::Light);
    assert_eq!(
        h.ctx.style_of(Theme::Light).visuals.panel_fill,
        Color32::from_rgb(32, 35, 38)
    );
    h.state_mut().plasma_palette = None;
    h.run_steps(3);
    assert_eq!(
        h.ctx.style_of(Theme::Light).visuals.panel_fill,
        Color32::from_rgb(221, 232, 227)
    );
}

#[test]
fn test_theme_editor_applies_both_preset_palettes() {
    use egui::{Color32, Theme, accesskit::Role};
    let mut h = harness();
    let choice = h.state().settings.theme;
    h.state_mut().pending.push(C::EditTheme);
    h.run_steps(3);
    h.get_by_role_and_label(Role::ComboBox, "預設配色").click();
    h.run_steps(3);
    h.get_by_label("Ocean").click();
    h.run_steps(3);
    assert_eq!(h.state().settings.theme_colors_light.panel, None);
    assert_eq!(h.state().settings.theme_colors_dark.panel, None);
    assert!(h.state().settings.theme_preset.is_empty());
    assert_eq!(h.state().appearance_preset_name(), "Ocean");
    assert_eq!(
        h.ctx.style_of(Theme::Light).visuals.panel_fill,
        Color32::from_rgb(221, 232, 227)
    );
    h.get_by_label("確定").click();
    h.run_steps(3);
    let settings = &h.state().settings;
    assert_eq!(settings.theme_colors(false).panel, Some([221, 232, 227]));
    assert_eq!(settings.theme_colors(true).panel, Some([15, 26, 36]));
    assert_eq!(settings.theme_colors_light, Default::default());
    assert_eq!(settings.theme_colors_dark, Default::default());
    assert_eq!(settings.theme, choice);
    assert_eq!(settings.theme_preset, "Ocean");
    let [r, g, b] = settings.theme_colors(false).border.unwrap();
    assert_eq!(
        h.ctx.style_of(Theme::Light).visuals.window_stroke.color,
        Color32::from_rgb(r, g, b)
    );
    h.state_mut().pending.push(C::EditTheme);
    h.run_steps(3);
    h.get_by_role_and_label(Role::ComboBox, "預設配色").click();
    h.run_steps(3);
    h.get_by_label("MadEdit 預設").click();
    h.run_steps(3);
    h.get_by_label("確定").click();
    h.run_steps(3);
    assert!(h.state().settings.theme_preset.is_empty());
    assert_eq!(
        h.ctx.style_of(Theme::Light).visuals.panel_fill,
        egui::Visuals::light().panel_fill
    );
}

#[test]
fn test_theme_editor_restores_both_default_palettes_on_apply() {
    use egui::{Color32, Theme};
    let mut h = harness();
    let light = [230, 225, 220];
    let dark = [25, 30, 35];
    h.state_mut().settings.theme_preset = "Ocean".into();
    h.state_mut().settings.theme_colors_light.panel = Some(light);
    h.state_mut().settings.theme_colors_dark.panel = Some(dark);
    h.state_mut().pending.extend([C::ToggleTheme, C::EditTheme]);
    h.run_steps(4);
    for accept in [false, true] {
        h.get_by_label("淺色").click();
        h.run_steps(3);
        h.get_by_label("還原預設色彩").click();
        h.run_steps(3);
        assert_eq!(
            h.ctx.style_of(Theme::Light).visuals.panel_fill,
            egui::Visuals::light().panel_fill
        );
        h.get_by_label(if accept { "套用" } else { "取消" }).click();
        h.run_steps(3);
        if !accept {
            assert_eq!(h.state().settings.theme_preset, "Ocean");
            assert_eq!(h.state().settings.theme_colors_light.panel, Some(light));
            assert_eq!(h.state().settings.theme_colors_dark.panel, Some(dark));
            assert_eq!(
                h.ctx.style_of(Theme::Light).visuals.panel_fill,
                Color32::from_rgb(230, 225, 220)
            );
            h.state_mut().pending.push(C::EditTheme);
            h.run_steps(3);
        }
    }
    assert!(h.state().settings.theme_preset.is_empty());
    assert_eq!(h.state().settings.theme_colors_light.panel, None);
    assert_eq!(h.state().settings.theme_colors_dark.panel, None);
    assert_eq!(
        h.ctx.style_of(Theme::Light).visuals.panel_fill,
        egui::Visuals::light().panel_fill
    );
    assert_eq!(
        h.ctx.style_of(Theme::Dark).visuals.panel_fill,
        egui::Visuals::dark().panel_fill
    );
}

/// 介面字型設定改變時會重建 egui 字型（不必重開程式）。
#[test]
fn test_ui_font_change_reapplies_fonts() {
    let mut h = harness();
    let font = h.state().fonts.editor_family.clone();
    assert!(!font.is_empty(), "the harness resolved an editor font");
    h.state_mut().settings.ui_font_family = font.clone();
    h.run_steps(3);
    assert_eq!(
        h.state().fonts.ui_family,
        font,
        "the interface font is applied after the setting changes"
    );
    h.state_mut().settings.ui_font_family.clear();
    h.run_steps(3);
    assert!(
        h.state().fonts.ui_family.is_empty(),
        "clearing the setting returns to automatic"
    );
}

#[test]
#[ignore]
fn temp_bench_output_panel() {
    use std::time::Instant;
    for lines in [1_000usize, 5_000, 20_000, 100_000] {
        let mut h = harness();
        {
            let runner = &mut h.state_mut().runner;
            runner.show = true;
            // 走正式路徑 push_line，超出上限的行會被截掉（與實際運行一致）
            for i in 0..lines {
                runner.push_line(format!(
                    "src/app/runner.rs:{i}: warning: something happened here"
                ));
            }
            runner.exit = Some(Ok(0));
        }
        h.run_steps(2);
        let t = Instant::now();
        h.run_steps(2);
        let frame = t.elapsed().as_secs_f64() / 2.0 * 1000.0;
        // 串流：每幀新增一行
        let t = Instant::now();
        for i in 0..5 {
            h.state_mut().runner.push_line(format!("+{i}"));
            h.run_steps(1);
        }
        let append = t.elapsed().as_secs_f64() / 5.0 * 1000.0;
        let state = h.state();
        println!(
            "pushed={lines} kept={} trimmed={} chars={} frame={frame:.1}ms append_frame={append:.1}ms",
            state.runner.lines.len(),
            state.runner.trimmed_lines,
            state.runner.text.len(),
        );
    }
}

/// Tools > Compare Files: the dialog defaults to the two most recent tabs, and comparing opens
/// the side-by-side window with moved lines counted and named navigation buttons.
#[test]
fn test_compare_files_dialog_opens_the_compare_window() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.txt");
    let b = dir.path().join("b.txt");
    std::fs::write(&a, "moved line\nsame 1\nsame 2\nold\n").unwrap();
    std::fs::write(&b, "new\nsame 1\nsame 2\nmoved line\n").unwrap();
    let mut h = harness();
    h.state_mut().open_path(&a);
    h.state_mut().open_path(&b);
    h.run_steps(3);
    h.state_mut().pending.push(C::CompareFiles);
    h.run_steps(3);
    let Some(Dialog::Compare {
        left,
        right,
        binary,
    }) = &h.state().dialog
    else {
        panic!("no Compare dialog")
    };
    // Open tabs store canonical paths, including when the temp directory is a symlink.
    let active_path = crate::core::display_path(&b.canonicalize().unwrap());
    let previous_path = crate::core::display_path(&a.canonicalize().unwrap());
    assert_eq!(left, &active_path, "left is the active tab");
    assert_eq!(right, &previous_path, "right is the previous tab");
    assert!(!binary);
    click_button(&mut h, "比較");
    assert!(
        h.state().dialog.is_none(),
        "the dialog closes once the window opens"
    );
    assert!(h.state().compare.as_ref().is_some_and(|v| !v.is_binary()));
    h.run_steps(2);
    let summary = h
        .query_all_by(|n| {
            n.role() == egui::accesskit::Role::Label
                && n.value()
                    .is_some_and(|l| l.contains("2 處差異") && l.contains("移動 2 行"))
        })
        .count();
    assert_eq!(
        summary, 1,
        "the summary counts both changes and both moved lines"
    );
    for label in ["上一個差異", "下一個差異"] {
        assert_eq!(
            h.query_all_by(|n| n.role() == egui::accesskit::Role::Button
                && n.label().as_deref() == Some(label))
                .count(),
            1,
            "{label}"
        );
    }
    assert_eq!(unnamed_buttons(&h), Vec::<String>::new());
    // The window is drawn inside the main one here, so its keys need the pointer over it.
    h.event(egui::Event::PointerGone);
    h.run_steps(1);
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(
        h.state().compare.is_some(),
        "keys typed elsewhere are not the compare window's"
    );
    h.get_by_label("下一個差異").hover();
    h.run_steps(1);
    // Alt+Down steps to the second difference; Escape closes the window.
    h.key_press_modifiers(Modifiers::ALT, Key::ArrowDown);
    h.run_steps(2);
    assert_eq!(h.state().compare.as_ref().unwrap().current(), Some(1));
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(h.state().compare.is_none());
}

#[test]
fn test_compare_merges_through_the_target_tab() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.txt");
    let b = dir.path().join("b.txt");
    std::fs::write(
        &a,
        "keep
old
end
only left
",
    )
    .unwrap();
    std::fs::write(
        &b,
        "keep
new
end
",
    )
    .unwrap();
    let mut h = harness();
    assert!(
        h.state_mut()
            .start_compare(&a.display().to_string(), &b.display().to_string(), false)
    );
    h.run_steps(3);
    h.get_by_label("合併到右側").hover();
    h.run_steps(1);
    // Alt+Right copies the first difference ("old") into b, opened in a tab for it.
    h.key_press_modifiers(Modifiers::ALT, Key::ArrowRight);
    h.run_steps(3);
    let lines = |h: &Harness<'static, App>, p: &std::path::Path| {
        h.state()
            .tabs
            .iter()
            .find(|t| {
                t.doc
                    .path
                    .as_deref()
                    .is_some_and(|q| crate::app::same_target(q, p))
            })
            .map(|t| t.doc.editor.lines.clone())
    };
    assert_eq!(lines(&h, &b).unwrap(), vec!["keep", "old", "end", ""]);
    assert_eq!(
        std::fs::read_to_string(&b).unwrap(),
        "keep
new
end
",
        "the merge is not saved by itself"
    );
    assert!(lines(&h, &a).is_none(), "the source file is not opened");
    // The window compares again: the next difference ("only left") is now current.
    let plan = h
        .state()
        .compare
        .as_ref()
        .unwrap()
        .merge_plan(false)
        .unwrap();
    assert_eq!(
        plan,
        crate::app::compare::MergePlan {
            side: 0,
            target: 3..4,
            expected: vec!["only left".to_string()],
            source_range: 3..3,
            source: Vec::new()
        }
    );
    // Alt+Left copies the right side's (empty) lines over it: a deletion in a, opened now.
    h.key_press_modifiers(Modifiers::ALT, Key::ArrowLeft);
    h.run_steps(3);
    assert_eq!(lines(&h, &a).unwrap(), vec!["keep", "old", "end", ""]);
    assert!(h.state().compare.as_ref().unwrap().is_identical());
    // Each merge is one undoable edit in its tab.
    let ti = h
        .state()
        .tabs
        .iter()
        .position(|t| {
            t.doc
                .path
                .as_deref()
                .is_some_and(|q| crate::app::same_target(q, &a))
        })
        .unwrap();
    assert!(h.state_mut().tabs[ti].doc.undo());
    assert_eq!(
        lines(&h, &a).unwrap(),
        vec!["keep", "old", "end", "only left", ""]
    );
    // The window notices the undo and compares again once the edits pause.
    for _ in 0..40 {
        h.run_steps(1);
        if !h.state().compare.as_ref().unwrap().is_identical() {
            break;
        }
    }
    assert!(
        !h.state().compare.as_ref().unwrap().is_identical(),
        "the undone merge is a difference again"
    );

    // A source edited after the comparison is not copied as it was: compare again and say so.
    h.state_mut().tabs[ti].doc.editor.lines[3] = "edited".into();
    h.key_press_modifiers(Modifiers::ALT, Key::ArrowDown);
    h.run_steps(2);
    assert_eq!(h.state().compare.as_ref().unwrap().current(), Some(0));
    h.key_press_modifiers(Modifiers::ALT, Key::ArrowRight);
    h.run_steps(3);
    assert!(
        matches!(h.state().confirm, Some(Confirm::Message { .. })),
        "a stale source is reported"
    );
    assert_eq!(
        lines(&h, &b).unwrap(),
        vec!["keep", "old", "end", ""],
        "b is unchanged"
    );
    h.state_mut().confirm = None;

    // Shortcuts other than the compare window's own keys still work over it (Ctrl+Z here).
    let tb = h
        .state()
        .tabs
        .iter()
        .position(|t| {
            t.doc
                .path
                .as_deref()
                .is_some_and(|q| crate::app::same_target(q, &b))
        })
        .unwrap();
    h.state_mut().active = tb;
    h.run_steps(1);
    h.get_by_label("合併到右側").hover();
    h.run_steps(1);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(3);
    assert_eq!(
        lines(&h, &b).unwrap(),
        vec!["keep", "new", "end", ""],
        "Ctrl+Z undid the merge into b"
    );
}

#[test]
fn test_compare_text_options_are_remembered_and_compare_again() {
    use egui_kittest::kittest::NodeT;
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.txt");
    let b = dir.path().join("b.txt");
    std::fs::write(&a, "Hello\r\n\r\nworld\r\n").unwrap();
    std::fs::write(&b, "hello\nworld\n").unwrap();
    let mut h = harness();
    assert!(h.state().settings.compare_ignore_eol && !h.state().settings.compare_ignore_case);
    assert!(
        h.state_mut()
            .start_compare(&a.display().to_string(), &b.display().to_string(), false)
    );
    h.run_steps(2);
    assert!(
        !h.state().compare.as_ref().unwrap().is_identical(),
        "case and a blank line differ"
    );
    // The window's toggles compare again and are kept in the settings.
    h.get_by_label("忽略大小寫").click();
    h.run_steps(2);
    h.get_by_label("忽略空白行").click();
    h.run_steps(2);
    assert!(
        h.state().settings.compare_ignore_case && h.state().settings.compare_ignore_blank_lines
    );
    assert!(
        h.state().compare.as_ref().unwrap().is_identical(),
        "only case and a blank line differed"
    );
    // Line endings now count: CRLF against LF on every terminated line.
    h.get_by_label("忽略換行符號差異（CRLF／LF／CR）").click();
    h.run_steps(2);
    assert!(!h.state().settings.compare_ignore_eol);
    assert!(
        !h.state().compare.as_ref().unwrap().is_identical(),
        "CRLF and LF differ now"
    );
    // The Compare dialog shows the same options.
    h.state_mut().compare = None;
    h.state_mut().pending.push(C::CompareFiles);
    h.run_steps(3);
    let checked = |h: &Harness<'static, App>, label: &str| {
        h.get_by_role_and_label(egui::accesskit::Role::Switch, label)
            .accesskit_node()
            .toggled()
            == Some(egui::accesskit::Toggled::True)
    };
    assert!(
        checked(&h, "忽略大小寫")
            && checked(&h, "忽略空白行")
            && !checked(&h, "忽略換行符號差異（CRLF／LF／CR）")
    );
    // Whitespace: off by default, switched on from the dialog and remembered.
    assert!(!checked(&h, "忽略空白字元差異（空格／Tab）"));
    h.get_by_role_and_label(
        egui::accesskit::Role::Switch,
        "忽略空白字元差異（空格／Tab）",
    )
    .click();
    h.run_steps(2);
    assert!(h.state().settings.compare_ignore_whitespace);
}

#[test]
fn test_compare_refreshes_from_tabs_without_rereading_the_other_file() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.txt");
    let b = dir.path().join("b.txt");
    std::fs::write(&a, "x\n").unwrap();
    std::fs::write(&b, "y\n").unwrap();
    let mut h = harness();
    h.state_mut().open_path(&a);
    h.run_steps(2);
    assert!(
        h.state_mut()
            .start_compare(&a.display().to_string(), &b.display().to_string(), false)
    );
    h.run_steps(2);
    assert!(!h.state().compare.as_ref().unwrap().is_identical());
    // b disappears from disk; editing a's tab still compares again, from the b already loaded.
    std::fs::remove_file(&b).unwrap();
    let ta = h
        .state()
        .tabs
        .iter()
        .position(|t| {
            t.doc
                .path
                .as_deref()
                .is_some_and(|q| crate::app::same_target(q, &a))
        })
        .unwrap();
    {
        let doc = &mut h.state_mut().tabs[ta].doc;
        doc.edit(crate::core::document::EditKind::Other, 0..1, |ed| {
            ed.lines[0] = "y".into()
        });
    }
    // Not on the edit's own frame: once the edits pause.
    h.run_steps(1);
    assert!(
        !h.state().compare.as_ref().unwrap().is_identical(),
        "not compared again on every keystroke"
    );
    for _ in 0..40 {
        h.run_steps(1);
        if h.state().compare.as_ref().is_some_and(|v| v.is_identical()) {
            break;
        }
    }
    assert!(
        h.state().compare.as_ref().unwrap().is_identical(),
        "compared again with the tab's text and the loaded b"
    );
    assert!(h.state().confirm.is_none(), "b was not read again");

    // Closing a's tab means reading a from disk again; with b gone too, the window says why
    // and closes.
    std::fs::remove_file(&a).unwrap();
    h.state_mut().tabs.remove(ta);
    h.state_mut().active = 0;
    for _ in 0..40 {
        h.run_steps(1);
        if h.state().compare.is_none() {
            break;
        }
    }
    assert!(
        h.state().compare.is_none(),
        "a comparison that can't be refreshed closes"
    );
    assert!(
        matches!(h.state().confirm, Some(Confirm::Message { .. })),
        "and says why"
    );
}

#[test]
fn test_compare_follows_tabs_with_any_path_spelling_and_waits_for_a_pause() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.txt");
    let b = dir.path().join("b.txt");
    std::fs::write(&a, "one\n").unwrap();
    std::fs::write(&b, "one\n").unwrap();
    let mut h = harness();
    h.state_mut().open_path(&a);
    h.run_steps(2);
    // The tab's path spelled as Save As leaves it (not canonical), unlike the compared path.
    let ta = h
        .state()
        .tabs
        .iter()
        .position(|t| {
            t.doc
                .path
                .as_deref()
                .is_some_and(|q| crate::app::same_target(q, &a))
        })
        .unwrap();
    h.state_mut().tabs[ta].doc.path = Some(dir.path().join(".").join("a.txt"));
    assert!(
        h.state_mut()
            .start_compare(&a.display().to_string(), &b.display().to_string(), false)
    );
    h.run_steps(2);
    assert!(h.state().compare.as_ref().unwrap().is_identical());
    let edit = |h: &mut Harness<'static, App>, text: &str| {
        let text = text.to_string();
        h.state_mut().tabs[ta]
            .doc
            .edit(crate::core::document::EditKind::Typing, 0..1, move |ed| {
                ed.lines[0] = text
            });
    };
    // Steady typing: each edit restarts the wait, so nothing is compared mid-typing.
    for i in 0..30 {
        edit(&mut h, &format!("typing {i}"));
        h.run_steps(1);
        assert!(
            h.state().compare.as_ref().unwrap().is_identical(),
            "compared again while typing, at edit {i}"
        );
    }
    // Alt+Right after the typing pauses: the comparison catches up first (no "file changed"
    // message), and the new difference, in view, is the one merged.
    h.get_by_label("合併到右側").hover();
    h.run_steps(1);
    h.key_press_modifiers(Modifiers::ALT, Key::ArrowRight);
    h.run_steps(3);
    assert!(h.state().confirm.is_none(), "no stale-file message");
    let tb = h
        .state()
        .tabs
        .iter()
        .position(|t| {
            t.doc
                .path
                .as_deref()
                .is_some_and(|q| crate::app::same_target(q, &b))
        })
        .unwrap();
    assert_eq!(h.state().tabs[tb].doc.editor.lines[0], "typing 29");
    // Once the edits pause, the window follows the tab spelled differently too.
    edit(&mut h, "paused");
    for _ in 0..40 {
        h.run_steps(1);
        if !h.state().compare.as_ref().unwrap().is_identical() {
            break;
        }
    }
    assert!(
        !h.state().compare.as_ref().unwrap().is_identical(),
        "the edit was compared after the pause"
    );
}

#[test]
fn test_compare_merge_after_an_edit_keeps_the_outlined_change() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.txt");
    let b = dir.path().join("b.txt");
    std::fs::write(&a, "top\nsame\nmid\nsame 2\nLEFT\nend\n").unwrap();
    std::fs::write(&b, "top\nsame\nmid\nsame 2\nRIGHT\nend\n").unwrap();
    let mut h = harness();
    h.state_mut().open_path(&a);
    h.run_steps(2);
    assert!(
        h.state_mut()
            .start_compare(&a.display().to_string(), &b.display().to_string(), false)
    );
    h.run_steps(2);
    assert_eq!(
        h.state().compare.as_ref().unwrap().current(),
        Some(0),
        "LEFT/RIGHT is outlined"
    );
    // An edit above it makes a new difference #0, shifting LEFT/RIGHT to #1.
    let ta = h
        .state()
        .tabs
        .iter()
        .position(|t| {
            t.doc
                .path
                .as_deref()
                .is_some_and(|q| crate::app::same_target(q, &a))
        })
        .unwrap();
    h.state_mut().tabs[ta]
        .doc
        .edit(crate::core::document::EditKind::Typing, 2..3, |ed| {
            ed.lines[2] = "MID".into()
        });
    h.get_by_label("合併到右側").hover();
    h.run_steps(1);
    h.key_press_modifiers(Modifiers::ALT, Key::ArrowRight);
    h.run_steps(3);
    // The outlined change was merged, not the new one at its old index.
    let tb = h
        .state()
        .tabs
        .iter()
        .position(|t| {
            t.doc
                .path
                .as_deref()
                .is_some_and(|q| crate::app::same_target(q, &b))
        })
        .unwrap();
    assert_eq!(
        h.state().tabs[tb].doc.editor.lines,
        vec!["top", "same", "mid", "same 2", "LEFT", "end", ""]
    );

    // If the outlined change itself was edited, nothing is merged on that press.
    std::fs::write(&b, "x\nRIGHT\n").unwrap();
    std::fs::write(&a, "x\nLEFT\n").unwrap();
    let mut h = harness();
    h.state_mut().open_path(&a);
    h.run_steps(2);
    assert!(
        h.state_mut()
            .start_compare(&a.display().to_string(), &b.display().to_string(), false)
    );
    h.run_steps(2);
    let ta = h
        .state()
        .tabs
        .iter()
        .position(|t| {
            t.doc
                .path
                .as_deref()
                .is_some_and(|q| crate::app::same_target(q, &a))
        })
        .unwrap();
    h.state_mut().tabs[ta]
        .doc
        .edit(crate::core::document::EditKind::Typing, 1..2, |ed| {
            ed.lines[1] = "LEFT edited".into()
        });
    // Merging before the window caught up (the same frame as the edit).
    h.state_mut().merge_compare(true);
    assert!(
        h.state()
            .status
            .as_ref()
            .is_some_and(|(m, _)| m.contains("差異已變更")),
        "the outlined change was edited"
    );
    assert!(
        !h.state().tabs.iter().any(|t| t
            .doc
            .path
            .as_deref()
            .is_some_and(|q| crate::app::same_target(q, &b))),
        "not merged: the outlined change was edited"
    );
    assert!(h.state().confirm.is_none());
    // The refreshed change is outlined now (it is in view); the next merge copies it as shown.
    h.run_steps(1);
    h.state_mut().merge_compare(true);
    let tb = h
        .state()
        .tabs
        .iter()
        .position(|t| {
            t.doc
                .path
                .as_deref()
                .is_some_and(|q| crate::app::same_target(q, &b))
        })
        .unwrap();
    assert_eq!(h.state().tabs[tb].doc.editor.lines[1], "LEFT edited");
}

#[test]
fn test_compare_merges_into_a_tab_opened_later_under_another_path_spelling() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.txt");
    let b = dir.path().join("b.txt");
    std::fs::write(&a, "new\n").unwrap();
    std::fs::write(&b, "old\n").unwrap();
    let mut h = harness();
    assert!(
        h.state_mut()
            .start_compare(&a.display().to_string(), &b.display().to_string(), false)
    );
    h.run_steps(2);
    // b is opened after the comparison started, its path spelled differently.
    h.state_mut().open_path(&b);
    let tb = h
        .state()
        .tabs
        .iter()
        .position(|t| {
            t.doc
                .path
                .as_deref()
                .is_some_and(|q| crate::app::same_target(q, &b))
        })
        .unwrap();
    h.state_mut().tabs[tb].doc.path = Some(dir.path().join(".").join("b.txt"));
    h.run_steps(2);
    h.state_mut().merge_compare(true);
    h.run_steps(2);
    assert_eq!(
        h.state().tabs[tb].doc.editor.lines[0],
        "new",
        "merged into that tab"
    );
    assert!(
        h.state().compare.as_ref().unwrap().is_identical(),
        "and the window follows it"
    );
    assert!(h.state().confirm.is_none());
}

#[test]
fn test_compare_merge_with_nothing_outlined_selects_first() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.txt");
    let b = dir.path().join("b.txt");
    std::fs::write(&a, "same\n").unwrap();
    std::fs::write(&b, "same\n").unwrap();
    let mut h = harness();
    h.state_mut().open_path(&a);
    h.run_steps(2);
    assert!(
        h.state_mut()
            .start_compare(&a.display().to_string(), &b.display().to_string(), false)
    );
    h.run_steps(2);
    let ta = h
        .state()
        .tabs
        .iter()
        .position(|t| {
            t.doc
                .path
                .as_deref()
                .is_some_and(|q| crate::app::same_target(q, &a))
        })
        .unwrap();
    h.state_mut().tabs[ta]
        .doc
        .edit(crate::core::document::EditKind::Typing, 0..1, |ed| {
            ed.lines[0] = "typed".into()
        });
    h.state_mut().merge_compare(true);
    assert!(
        h.state()
            .status
            .as_ref()
            .is_some_and(|(m, _)| m.contains("再按一次")),
        "{:?}",
        h.state().status
    );
    assert!(
        !h.state().tabs.iter().any(|t| t
            .doc
            .path
            .as_deref()
            .is_some_and(|q| crate::app::same_target(q, &b))),
        "nothing merged yet"
    );
}

#[test]
fn test_compare_dialog_picks_sides_from_open_files() {
    use eframe::egui::accesskit::Role;
    use egui_kittest::kittest::NodeT;
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("alpha.txt");
    let b = dir.path().join("beta.txt");
    std::fs::write(&a, "a\n").unwrap();
    std::fs::write(&b, "b\n").unwrap();
    // With nothing open, the list buttons are there but disabled.
    let mut h = harness();
    h.state_mut().pending.push(C::CompareFiles);
    h.run_steps(3);
    let list = h.get_by_role_and_label(Role::Button, "從已開啟的檔案選擇 右側檔案");
    assert!(
        list.accesskit_node().is_disabled(),
        "no saved files are open"
    );
    h.state_mut().dialog = None;
    h.state_mut().open_path(&a);
    h.state_mut().open_path(&b);
    h.run_steps(3);
    h.state_mut().pending.push(C::CompareFiles);
    h.run_steps(3);
    // The right side starts as the previous tab (alpha); pick beta from the list instead.
    h.get_by_role_and_label(Role::Button, "從已開啟的檔案選擇 右側檔案")
        .click();
    h.run_steps(2);
    let items: Vec<String> = h
        .query_all_by(|n| {
            n.role() == Role::Button && n.label().is_some_and(|l| l.contains(".txt    "))
        })
        .filter_map(|n| n.accesskit_node().label())
        .collect();
    assert_eq!(items.len(), 2, "both open files are listed: {items:?}");
    h.get_by_label_contains("beta.txt    ").click();
    h.run_steps(2);
    let Some(Dialog::Compare { left, right, .. }) = &h.state().dialog else {
        panic!("no Compare dialog")
    };
    let beta_path = crate::core::display_path(&b.canonicalize().unwrap());
    assert_eq!(right, &beta_path);
    assert_eq!(
        left, &beta_path,
        "the left side is unchanged (the active tab)"
    );
    assert!(
        h.query_by_label_contains("alpha.txt    ").is_none(),
        "the list closes after a choice"
    );
}

#[test]
fn test_compare_binary_and_unreadable_files() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.bin");
    let b = dir.path().join("b.bin");
    std::fs::write(&a, b"abcdef").unwrap();
    std::fs::write(&b, b"abXdef").unwrap();
    let mut h = harness();
    h.state_mut().pending.push(C::CompareBinary);
    h.run_steps(3);
    let missing = dir.path().join("missing.bin");
    if let Some(Dialog::Compare {
        left,
        right,
        binary,
    }) = &mut h.state_mut().dialog
    {
        assert!(*binary, "Compare as Binary presets the option");
        *left = a.display().to_string();
        *right = missing.display().to_string();
    }
    h.run_steps(2);
    click_button(&mut h, "比較");
    assert!(
        matches!(h.state().confirm, Some(Confirm::Message { .. })),
        "a missing file reports an error"
    );
    assert!(
        h.state().dialog.is_some() && h.state().compare.is_none(),
        "the dialog stays open to fix the path"
    );
    h.state_mut().confirm = None;
    if let Some(Dialog::Compare { right, .. }) = &mut h.state_mut().dialog {
        *right = b.display().to_string();
    }
    h.run_steps(2);
    click_button(&mut h, "比較");
    assert!(h.state().compare.as_ref().is_some_and(|v| v.is_binary()));
    h.run_steps(2);
    assert!(
        h.query_all_by(|n| n.value().is_some_and(|l| l.contains("1 個位元組不同")))
            .next()
            .is_some()
    );
}

#[test]
fn test_compare_large_files_warn_then_compare_in_the_background() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.bin");
    let b = dir.path().join("b.bin");
    let mut data = vec![0u8; 10 * 1024 * 1024 + 1];
    std::fs::write(&a, &data).unwrap();
    data[100] = 1;
    std::fs::write(&b, &data).unwrap();
    let mut h = harness();
    h.state_mut().pending.push(C::CompareBinary);
    h.run_steps(3);
    if let Some(Dialog::Compare { left, right, .. }) = &mut h.state_mut().dialog {
        *left = a.display().to_string();
        *right = b.display().to_string();
    }
    h.run_steps(2);
    click_button(&mut h, "比較");
    assert!(
        matches!(&h.state().confirm, Some(Confirm::LargeCompare { big, binary: true, .. }) if big == &a),
        "a file over 10 MiB asks first"
    );
    assert!(h.state().compare.is_none() && h.state().compare_job.is_none());
    // Escape cancels the warning only: the Compare dialog stays open.
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(h.state().confirm.is_none() && h.state().compare_job.is_none());
    assert!(
        matches!(h.state().dialog, Some(Dialog::Compare { .. })),
        "the dialog stays open after cancelling the warning"
    );
    click_button(&mut h, "比較");
    click_button(&mut h, "仍要比較");
    assert!(h.state().confirm.is_none());
    let start = std::time::Instant::now();
    while h.state().compare.is_none() {
        assert!(
            start.elapsed() < std::time::Duration::from_secs(120),
            "the background comparison did not finish"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
        h.run_steps(1);
    }
    assert!(h.state().compare_job.is_none());
    assert!(
        h.state().dialog.is_none(),
        "the dialog closes once the result is shown"
    );
    h.run_steps(2);
    assert!(
        h.query_all_by(|n| n.value().is_some_and(|l| l.contains("1 個位元組不同")))
            .next()
            .is_some()
    );
}

#[test]
fn test_compare_running_modal_cancels_and_reports_a_failed_worker() {
    let mut h = harness();
    let (job, tx) = super::compare::CompareJob::pending("a.bin ↔ b.bin");
    h.state_mut().compare_job = Some(job);
    h.run_steps(3);
    let shown = |h: &Harness<'static, App>, text: &str| {
        h.query_all_by(|n| n.label().or(n.value()).is_some_and(|l| l.contains(text)))
            .next()
            .is_some()
    };
    assert!(
        shown(&h, "比較中…") && shown(&h, "a.bin ↔ b.bin"),
        "the modal names the files being compared"
    );
    // The modal is centred in the window (1000 × 700).
    let title = h
        .query_all_by(|n| n.label().or(n.value()).as_deref() == Some("比較中…"))
        .next()
        .unwrap()
        .rect();
    let cancel = h
        .get_by(|n| {
            n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("取消")
        })
        .rect();
    let centre = egui::pos2(
        (title.left() + cancel.right()) / 2.0,
        (title.top() + cancel.bottom()) / 2.0,
    );
    assert!(
        (centre.x - 500.0).abs() < 30.0 && (centre.y - 350.0).abs() < 40.0,
        "modal centred, got {centre:?}"
    );
    // Shortcuts do not reach the editor behind the modal.
    h.state_mut().pending.clear();
    h.key_press_modifiers(Modifiers::COMMAND, Key::N);
    h.run_steps(2);
    assert_eq!(h.state().tabs.len(), 1, "Ctrl+N is ignored while comparing");
    click_button(&mut h, "取消");
    assert!(h.state().compare_job.is_none() && h.state().compare.is_none());
    assert!(
        h.state()
            .status
            .as_ref()
            .is_some_and(|(s, _)| s == "已取消比較")
    );
    drop(tx);
    // Escape cancels too.
    let (job, _tx) = super::compare::CompareJob::pending("x ↔ y");
    h.state_mut().compare_job = Some(job);
    h.run_steps(3);
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(h.state().compare_job.is_none());
    // A worker that ends without a result (a panic) reports an error.
    let (job, tx) = super::compare::CompareJob::pending("x ↔ y");
    h.state_mut().compare_job = Some(job);
    h.run_steps(2);
    drop(tx);
    h.run_steps(2);
    assert!(h.state().compare_job.is_none());
    assert!(
        matches!(&h.state().confirm, Some(Confirm::Message { text, .. }) if text == "比較時發生錯誤")
    );
    // On a small window its Cancel button stays reachable.
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size([400.0, 300.0])
        .build_eframe(|cc| App::new(cc, Vec::new(), None));
    h.state_mut().settings.ui_language = crate::core::settings::UiLanguage::ZhTw;
    h.run_steps(3);
    let (job, _tx) = super::compare::CompareJob::pending(
        "a-rather-long-file-name.bin ↔ another-long-file-name.bin",
    );
    h.state_mut().compare_job = Some(job);
    h.run_steps(4);
    let r = h
        .get_by(|n| {
            n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("取消")
        })
        .rect();
    assert!(
        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0)).contains_rect(r),
        "取消 at {r:?} is off screen"
    );
}

/// Color a text shape is actually drawn in, for every text shape whose string is `label`.
fn drawn_text_colors(h: &Harness<'static, App>, label: &str) -> Vec<egui::Color32> {
    let mut out = Vec::new();
    let mut shapes: Vec<&egui::Shape> = h.output().shapes.iter().map(|c| &c.shape).collect();
    while let Some(shape) = shapes.pop() {
        match shape {
            egui::Shape::Vec(v) => shapes.extend(v.iter()),
            egui::Shape::Text(t) if t.galley.text() == label => {
                let section = t.galley.job.sections.first().map(|s| s.format.color);
                out.push(t.override_text_color.unwrap_or(match section {
                    Some(c) if c != egui::Color32::PLACEHOLDER => c,
                    _ => t.fallback_color,
                }));
            }
            _ => {}
        }
    }
    out
}

#[test]
fn test_light_preset_text_color_keeps_selected_items_readable() {
    let mut h = harness();
    let ctx = h.ctx.clone();
    h.state_mut()
        .set_theme(&ctx, crate::core::settings::ThemeChoice::Light);
    h.state_mut().settings.theme_preset = "Nord".into();
    let text = h
        .state()
        .settings
        .theme_colors(false)
        .text
        .expect("Nord sets a text color");
    h.state_mut().pending.push(C::EditTheme);
    h.run_steps(3);
    let [r, g, b] = text;
    let preset_text = egui::Color32::from_rgb(r, g, b);
    // Selected items sit on the blue accent and keep their light text.
    for label in ["淺色", "主題編輯器"] {
        let colors = drawn_text_colors(&h, label);
        assert!(!colors.is_empty(), "{label} not drawn");
        for color in colors.iter().filter(|c| **c != preset_text) {
            let [r, g, b, _] = color.to_array();
            assert!(
                r.min(g).min(b) >= 200,
                "{label} drawn in {color:?}, too dark for the accent"
            );
        }
        assert!(
            colors.iter().any(|c| *c != preset_text),
            "{label} still uses the preset text color {preset_text:?} on the accent: {colors:?}"
        );
    }
    // Ordinary labels still follow the preset.
    assert!(
        drawn_text_colors(&h, "深色").contains(&preset_text),
        "unselected choice uses the preset text color"
    );
}

#[test]
fn test_line_number_gutter_stays_compact() {
    let dir = std::env::temp_dir().join(format!("madedit-gutter-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("long.c");
    std::fs::write(&file, "int x;\n".repeat(1500)).unwrap();
    let mut h = harness();
    h.state_mut().open_path(&file);
    let mut left = |numbers: bool, bookmarks: bool, folding: bool| {
        let s = &mut h.state_mut().settings;
        (s.show_line_numbers, s.show_bookmarks, s.code_folding) = (numbers, bookmarks, folding);
        h.run_steps(3);
        let state = h.state();
        state.tabs[state.active].view.text_rect.left()
    };
    let bare = left(false, false, false);
    let numbers = left(true, false, false);
    let bookmarks = left(true, true, false);
    let folding = left(true, true, true);
    let cell = h.state().widths.cell_w;
    // Four digits plus 4 px on each side; the bookmark strip and fold column add 12 and 14 px.
    assert!(
        (numbers - bare - (4.0 * cell + 8.0)).abs() < 0.01,
        "{numbers} - {bare}"
    );
    assert!((bookmarks - numbers - 12.0).abs() < 0.01);
    assert!((folding - bookmarks - 14.0).abs() < 0.01);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_ruler_spans_the_scroll_bar_column_and_the_bar_stays_below_it() {
    let dir = std::env::temp_dir().join(format!("madedit-ruler-bar-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("long.txt");
    std::fs::write(&file, "text\n".repeat(500)).unwrap();
    let mut h = harness();
    h.state_mut().settings.show_ruler = true;
    h.state_mut().open_path(&file);
    h.run_steps(3);
    let text_rect = {
        let state = h.state();
        state.tabs[state.active].view.text_rect
    };
    // Hover the editor so the overlay scroll bar is drawn.
    h.event(Event::PointerMoved(
        text_rect.right_center() - egui::vec2(2.0, 0.0),
    ));
    h.run_steps(20);
    let mut rects = Vec::new();
    let mut shapes: Vec<&egui::Shape> = h.output().shapes.iter().map(|c| &c.shape).collect();
    while let Some(shape) = shapes.pop() {
        match shape {
            egui::Shape::Vec(v) => shapes.extend(v.iter()),
            egui::Shape::Rect(r) => rects.push(r.rect),
            _ => {}
        }
    }
    let bar_column = text_rect.right()..text_rect.right() + 14.0;
    let ruler = rects
        .iter()
        .find(|r| {
            (r.bottom() - text_rect.top()).abs() < 0.5
                && r.right() >= bar_column.end - 0.5
                && r.left() <= text_rect.left()
        })
        .unwrap_or_else(|| panic!("the ruler band reaches the right edge: {rects:?}"));
    // Shapes in the scroll bar column inside the editor (the toolbar above is not part of it).
    let bar: Vec<_> = rects
        .iter()
        .filter(|r| {
            bar_column.contains(&r.center().x) && r.height() > 4.0 && r.bottom() > ruler.top()
        })
        .collect();
    assert!(!bar.is_empty(), "scroll bar drawn");
    assert!(
        bar.iter().all(|r| r.top() >= text_rect.top() - 0.5),
        "scroll bar stays below the ruler at {}: {bar:?}",
        text_rect.top()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_theme_editor_preview_switch_changes_the_interface_without_saving() {
    use crate::core::settings::ThemeChoice;
    use egui::accesskit::Role;
    let mut h = harness();
    let ctx = h.ctx.clone();
    h.state_mut().set_theme(&ctx, ThemeChoice::Light);
    h.state_mut().pending.push(C::EditTheme);
    h.run_steps(3);
    assert!(!App::is_dark(&ctx));
    let choose = |h: &mut Harness<'static, App>, label: &str| {
        h.get_by(|n| n.role() == Role::RadioButton && n.label().as_deref() == Some(label))
            .click();
        h.run_steps(3);
    };
    // Preview Dark: the whole interface turns dark, but nothing is saved.
    choose(&mut h, "深色");
    assert!(App::is_dark(&ctx), "the interface follows the preview");
    assert_eq!(h.state().settings.theme, ThemeChoice::Light);
    // Another Options page shows the saved appearance again.
    if let Some(Dialog::Options(st)) = &mut h.state_mut().dialog {
        st.tab = 0;
    }
    h.run_steps(3);
    assert!(!App::is_dark(&ctx));
    if let Some(Dialog::Options(st)) = &mut h.state_mut().dialog {
        st.tab = super::dialogs::OPTIONS_THEME_TAB;
    }
    h.run_steps(3);
    assert!(
        App::is_dark(&ctx),
        "returning to the page restores its preview"
    );
    // The toolbar theme toggle moves the preview with it.
    h.state_mut().pending.push(C::ToggleTheme);
    h.run_steps(3);
    assert!(!App::is_dark(&ctx));
    assert_eq!(h.state().settings.theme, ThemeChoice::Light);
    choose(&mut h, "深色");
    // Cancel closes the editor and returns to the saved appearance.
    click_button(&mut h, "取消");
    assert!(h.state().dialog.is_none());
    assert!(!App::is_dark(&ctx));
    assert_eq!(h.state().settings.theme, ThemeChoice::Light);
}

#[test]
fn test_options_switches_match_control_height_and_every_page_has_a_heading() {
    use egui::accesskit::Role;
    let mut h = harness();
    h.state_mut().pending.push(C::Options);
    h.run_steps(3);
    // General: Interface theme switch next to the combo boxes.
    let combo = h
        .query_all_by(|n| n.role() == Role::ComboBox)
        .next()
        .expect("combo box")
        .rect()
        .height();
    let choices: Vec<_> = h
        .query_all_by(|n| n.role() == Role::RadioButton)
        .map(|n| n.rect())
        // Below the toolbar's icon choices.
        .filter(|rect| rect.top() > 100.0)
        .collect();
    assert!(!choices.is_empty(), "Interface theme switch");
    for rect in choices {
        // Each choice sits inside a 2 px margin and a 1 px border.
        assert!(
            (rect.height() + 6.0 - combo).abs() < 0.5,
            "switch {} + 6 vs combo box {combo}",
            rect.height()
        );
    }
    // New Document starts with a heading like the other pages.
    if let Some(Dialog::Options(st)) = &mut h.state_mut().dialog {
        st.tab = 2;
    }
    h.run_steps(3);
    h.get_by_label("新文件預設值");
}

#[test]
fn test_find_options_stack_in_one_column_and_find_in_files_has_headings() {
    use egui::accesskit::Role;
    let mut h = harness();
    h.state_mut().pending.push(C::Replace);
    h.run_steps(3);
    h.state_mut().find.options_open = true;
    h.run_steps(3);
    // 每個選項都有繪製；普通開關（無行內附加控件）共用同一左緣，含附加控件的
    // 兩行（正則方言、過濾顯示/隱藏）開關位置不同，但仍與其他行同樣逐行堆疊。
    for l in ["全字比對", "區分大小寫", "使用正則", "循環", "過濾行"] {
        assert!(!drawn_text_sizes(&h, l).is_empty(), "{l} drawn");
    }
    let plain_labels = ["全字比對", "區分大小寫", "循環"];
    let plain_rects: Vec<_> = plain_labels
        .iter()
        .map(|l| {
            h.get_by(|n| n.role() == Role::Switch && n.label().as_deref() == Some(*l))
                .rect()
        })
        .collect();
    for pair in plain_rects.windows(2) {
        assert!((pair[0].left() - pair[1].left()).abs() < 0.5, "{pair:?}");
        assert!(pair[1].top() >= pair[0].bottom(), "{pair:?}");
    }
    for l in ["使用正則", "過濾行"] {
        let rect = h
            .get_by(|n| n.role() == Role::Switch && n.label().as_deref() == Some(l))
            .rect();
        assert!(
            plain_rects[1].top() <= rect.top(),
            "{l} stacks below the rows above it"
        );
    }
    // Find in Files: the query card has a heading like the cards below it.
    h.state_mut().pending.push(C::FindInFiles);
    h.run_steps(3);
    h.get_by_label("搜尋內容");
    h.get_by_label("搜尋範圍");
}

#[test]
fn test_find_window_and_find_in_files_share_title_text_switches_and_history() {
    use egui::accesskit::Role;
    let mut h = harness();
    h.state_mut().settings.recent_finds = vec!["alpha".into(), "beta".into()];
    h.state_mut().settings.search_scope = crate::core::settings::SearchScope::CurrentFile;
    h.state_mut().pending.push(C::Replace);
    h.run_steps(3);
    // Labels, status and buttons are body-sized text like the dialogs', not a smaller size.
    let body = h.ctx.global_style().text_styles[&egui::TextStyle::Body].size;
    for text in ["下一個", "全部取代", "當前文件", "選定文字", "所有打開文件"]
    {
        let sizes = drawn_text_sizes(&h, text);
        assert!(!sizes.is_empty(), "{text} drawn");
        assert!(
            sizes.iter().all(|s| *s == body),
            "{text}: {sizes:?} vs {body}"
        );
    }
    // "In" scope is a radio group, and picking 選定文字 flips the setting.
    h.get_by(|n| n.role() == Role::RadioButton && n.label().as_deref() == Some("選定文字"))
        .click();
    h.run_steps(2);
    assert!(h.state_mut().settings.search_scope == crate::core::settings::SearchScope::Selection);
    h.state_mut().settings.search_scope = crate::core::settings::SearchScope::CurrentFile;
    h.state_mut().pending.push(C::FindInFiles);
    h.run_steps(3);
    // Both windows have the dialogs' title bar: the same title size and close button.
    let find_title = drawn_text_sizes(&h, "尋找和取代");
    let fif_title = drawn_text_sizes(&h, "在檔案中尋找／取代");
    assert!(
        !find_title.is_empty() && find_title == fif_title,
        "{find_title:?} vs {fif_title:?}"
    );
    let closes = h
        .query_all_by(|n| n.role() == Role::Button && n.label().as_deref() == Some("Close window"));
    assert_eq!(closes.count(), 2);
    // Close the find window by its own title-bar button; the dialog stays.
    let find_close = h
        .query_all_by(|n| n.role() == Role::Button && n.label().as_deref() == Some("Close window"))
        .max_by(|a, b| a.rect().left().total_cmp(&b.rect().left()))
        .unwrap();
    find_close.click();
    h.run_steps(3);
    assert!(!h.state_mut().find.visible);
    assert!(h.state_mut().dialog.is_some());
    // Find in Files offers the find history beside its query field (the other button of that
    // name is the quick search box's, at the top of the window).
    h.query_all_by_label("尋找歷史")
        .max_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .unwrap()
        .click();
    h.run_steps(2);
    h.get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some("beta"))
        .click();
    h.run_steps(2);
    let query = |h: &mut Harness<'static, App>| match &h.state_mut().dialog {
        Some(super::Dialog::FindInFiles { query, .. }) => query.clone(),
        _ => panic!("Find in Files closed"),
    };
    assert_eq!(query(&mut h), "beta");
    assert!(!h.state_mut().fif.query_history_open);
    // Searching from the dialog puts the query first in the shared history.
    if let Some(super::Dialog::FindInFiles { query, .. }) = &mut h.state_mut().dialog {
        *query = "gamma".into();
    }
    h.state_mut().settings.find_in_files.opened_files_only = true;
    h.run_steps(2);
    h.get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some("全部尋找"))
        .click();
    h.run_steps(3);
    assert_eq!(h.state_mut().settings.recent_finds[0], "gamma");
}

#[test]
fn test_find_window_tab_strip_meets_the_title_divider() {
    use egui::accesskit::Role;
    let mut h = harness();
    h.state_mut().pending.push(C::Replace);
    h.run_steps(3);
    let close = h
        .get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some("Close window"))
        .rect();
    let visuals = h.ctx.global_style().visuals.clone();
    let strip_fill = if visuals.dark_mode {
        visuals.panel_fill
    } else {
        visuals.panel_fill.gamma_multiply(0.95)
    };
    let mut title = None;
    let mut bands = Vec::new();
    let mut shapes: Vec<&egui::Shape> = h.output().shapes.iter().map(|c| &c.shape).collect();
    while let Some(shape) = shapes.pop() {
        match shape {
            egui::Shape::Vec(v) => shapes.extend(v.iter()),
            // The title bar: its own fill behind the close button, whose bottom edge is the
            // divider between title and content.
            egui::Shape::Rect(r)
                if r.rect.contains_rect(close)
                    && r.rect.width() > 200.0
                    && r.rect.height() < 60.0
                    && r.corner_radius.sw == 0 =>
            {
                // The smallest such rect: outside macOS the toolbar panel below the custom
                // title bar also holds the close button.
                if title.is_none_or(|t: egui::Rect| r.rect.area() < t.area()) {
                    title = Some(r.rect)
                }
            }
            // Candidates for the tab strip: bands in the strip colour below the close button.
            egui::Shape::Rect(r)
                if r.fill == strip_fill
                    && r.rect.top() > close.top()
                    && r.rect.top() < close.bottom() + 30.0 =>
            {
                bands.push(r.rect)
            }
            _ => {}
        }
    }
    let title = title.expect("title bar");
    let divider = title.bottom();
    // The find window's strip spans the window from edge to edge, like its title bar.
    let strip = bands
        .iter()
        .find(|r| {
            (r.left() - title.left()).abs() <= 1.5 && (r.right() - title.right()).abs() <= 1.5
        })
        .expect("tab strip")
        .top();
    assert!(
        (strip - divider).abs() <= 1.0,
        "tab strip starts at {strip}, title divider at {divider}"
    );
}

#[test]
fn test_find_in_files_fields_line_up_and_replace_all_reads_as_risky() {
    use egui::accesskit::Role;
    let mut h = harness();
    h.state_mut().pending.push(C::FindInFiles);
    h.run_steps(3);
    let button = |h: &Harness<'static, App>, label: &str| {
        h.query_all_by(|n| n.role() == Role::Button && n.label().as_deref() == Some(label))
            .max_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
            .unwrap()
            .rect()
    };
    // The history and browse buttons are one size, so the fields before them end together.
    let buttons = [
        button(&h, "尋找歷史"),
        button(&h, "取代歷史"),
        button(&h, "選擇資料夾"),
    ];
    for b in &buttons[1..] {
        assert!(
            (b.size() - buttons[0].size()).length() < 0.5,
            "{b:?} vs {:?}",
            buttons[0]
        );
        assert!(
            (b.right() - buttons[0].right()).abs() < 0.5,
            "{b:?} vs {:?}",
            buttons[0]
        );
    }
    let fields: Vec<egui::Rect> = h
        .query_all_by(|n| n.role() == Role::TextInput)
        .map(|n| n.rect())
        .filter(|r| {
            buttons
                .iter()
                .any(|b| (r.center().y - b.center().y).abs() < 2.0)
        })
        .collect();
    assert_eq!(fields.len(), 3, "{fields:?}");
    for f in &fields {
        assert!((f.right() - fields[0].right()).abs() < 0.5, "{fields:?}");
        // As tall as the field they follow.
        assert!(
            (f.height() - buttons[0].height()).abs() < 1.0,
            "{f:?} vs {:?}",
            buttons[0]
        );
    }
    // The disk warning sits in the query card, between Replace and the scope heading.
    let warning = drawn_text_rects(
        &h,
        "取代未開啟的檔案會直接寫入磁碟且無法復原；已開啟的檔案在編輯器中取代，可復原。",
    );
    let scope = h.get_by_label("搜尋範圍").rect();
    assert!(!warning.is_empty());
    assert!(warning[0].top() > buttons[1].bottom() && warning[0].bottom() < scope.top());
    // Replace All is drawn in the error colour, like other risky actions.
    let error = h.ctx.global_style().visuals.error_fg_color;
    let mut colors = Vec::new();
    let mut shapes: Vec<&egui::Shape> = h.output().shapes.iter().map(|c| &c.shape).collect();
    while let Some(shape) = shapes.pop() {
        match shape {
            egui::Shape::Vec(v) => shapes.extend(v.iter()),
            egui::Shape::Text(t) if t.galley.text() == "全部取代" => {
                colors.extend(t.galley.job.sections.iter().map(|s| s.format.color))
            }
            _ => {}
        }
    }
    assert!(!colors.is_empty());
    // Disabled while the query is empty, which fades the colour but keeps its hue.
    assert!(
        colors
            .iter()
            .all(|c| c.r() > c.g() && c.r() > c.b() && error.r() > error.g()),
        "{colors:?}"
    );
}

#[test]
fn test_options_number_fields_drop_downs_and_print_fields_line_up_and_are_named() {
    use egui::accesskit::Role;
    let mut h = harness();
    h.state_mut().pending.push(C::Options);
    h.run_steps(3);
    let rects = |h: &Harness<'static, App>, role: Role| -> Vec<egui::Rect> {
        h.query_all_by(|n| n.role() == role)
            .map(|n| n.rect())
            .collect()
    };
    // General: every drop-down, the open mode one included, shares one left edge.
    let combos = rects(&h, Role::ComboBox);
    assert!(combos.len() >= 5, "{combos:?}");
    for c in &combos {
        assert!((c.left() - combos[0].left()).abs() < 0.5, "{combos:?}");
    }
    // Edit: number fields are one width whatever their digits ("4", "80", "100").
    if let Some(super::Dialog::Options(st)) = &mut h.state_mut().dialog {
        st.tab = 1;
    }
    h.run_steps(3);
    let numbers = rects(&h, Role::SpinButton);
    assert!(numbers.len() >= 5, "{numbers:?}");
    for n in &numbers {
        assert!((n.width() - numbers[0].width()).abs() < 0.5, "{numbers:?}");
        assert!((n.left() - numbers[0].left()).abs() < 0.5, "{numbers:?}");
        assert!(n.width() >= super::form::NUMBER_WIDTH - 0.5, "{n:?}");
    }
    // ...and filled like the page's text field (the date format), not like a button.
    let text_field = rects(&h, Role::TextInput);
    let fill_at = |h: &Harness<'static, App>, at: egui::Rect| {
        let mut fills = Vec::new();
        let mut shapes: Vec<&egui::Shape> = h.output().shapes.iter().map(|c| &c.shape).collect();
        while let Some(shape) = shapes.pop() {
            match shape {
                egui::Shape::Vec(v) => shapes.extend(v.iter()),
                egui::Shape::Rect(r)
                    if (r.rect.center() - at.center()).length() < 1.0
                        && r.fill != egui::Color32::TRANSPARENT =>
                {
                    fills.push(r.fill)
                }
                _ => {}
            }
        }
        fills
    };
    let field_fill = fill_at(&h, *text_field.first().expect("date format field"));
    assert!(!field_fill.is_empty());
    for n in &numbers {
        assert_eq!(fill_at(&h, *n), field_fill, "{n:?}");
    }
    // Print: the header and footer parts are named and show which part they are.
    if let Some(super::Dialog::Options(st)) = &mut h.state_mut().dialog {
        st.tab = 3;
    }
    h.run_steps(3);
    for name in [
        "頁首 左",
        "頁首 中",
        "頁首 右",
        "頁尾 左",
        "頁尾 中",
        "頁尾 右",
    ] {
        h.get_by(|n| n.role() == Role::TextInput && n.label().as_deref() == Some(name));
    }
}

/// Fills of the non-transparent rects painted centred on `at`.
fn fills_at(h: &Harness<'static, App>, at: egui::Rect) -> Vec<egui::Color32> {
    let mut fills = Vec::new();
    let mut shapes: Vec<&egui::Shape> = h.output().shapes.iter().map(|c| &c.shape).collect();
    while let Some(shape) = shapes.pop() {
        match shape {
            egui::Shape::Vec(v) => shapes.extend(v.iter()),
            egui::Shape::Rect(r)
                if (r.rect.center() - at.center()).length() < 1.0
                    && r.fill != egui::Color32::TRANSPARENT =>
            {
                fills.push(r.fill)
            }
            _ => {}
        }
    }
    fills
}

#[test]
fn test_dark_text_number_and_multiline_fields_share_the_softer_fill() {
    use egui::accesskit::Role;
    let mut h = harness();
    assert!(
        h.ctx.global_style().visuals.dark_mode,
        "harness starts dark"
    );
    let soft = egui::Color32::from_gray(24);
    // Options > Edit: the date format text field and the number fields.
    h.state_mut().pending.push(C::Options);
    h.run_steps(3);
    if let Some(super::Dialog::Options(st)) = &mut h.state_mut().dialog {
        st.tab = 1;
    }
    h.run_steps(3);
    // The dialog's field, not the quick search box at the top of the window.
    let text = h
        .query_all_by(|n| n.role() == Role::TextInput)
        .map(|n| n.rect())
        .max_by(|a, b| a.top().total_cmp(&b.top()))
        .unwrap();
    assert_eq!(fills_at(&h, text), [soft], "text field");
    let number = h
        .query_all_by(|n| n.role() == Role::SpinButton)
        .next()
        .unwrap()
        .rect();
    assert_eq!(fills_at(&h, number), [soft], "number field");
    h.state_mut().dialog = None;
    h.run_steps(2);
    // The find window's multiline box paints its own background: the same fill.
    h.state_mut().pending.push(C::Find);
    h.run_steps(3);
    // Its background: a rounded rect several rows tall in the window's right half.
    let mut boxes = Vec::new();
    let mut shapes: Vec<&egui::Shape> = h.output().shapes.iter().map(|c| &c.shape).collect();
    while let Some(shape) = shapes.pop() {
        match shape {
            egui::Shape::Vec(v) => shapes.extend(v.iter()),
            egui::Shape::Rect(r)
                if r.corner_radius.nw == 6
                    && r.fill != egui::Color32::TRANSPARENT
                    && r.rect.height() > 60.0
                    && r.rect.height() < 140.0
                    && r.rect.width() > 200.0
                    && r.rect.left() > 400.0 =>
            {
                boxes.push(r.fill)
            }
            _ => {}
        }
    }
    assert_eq!(boxes, [soft], "find box");
}

#[test]
fn test_font_dialog_names_auto_like_options_spaces_evenly_and_resets_size() {
    use egui::accesskit::Role;
    let mut h = harness();
    h.state_mut().settings.font_family.clear();
    h.state_mut().settings.font_size = 22.0;
    h.state_mut().pending.push(C::SetFont);
    h.run_steps(3);
    // The automatic choice reads like Options > General's editor font.
    let auto = format!("自動（{}）", super::fonts::BUNDLED_EDITOR_FAMILY);
    h.get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some(auto.as_str()));
    // Filter, list, size card and note are spaced evenly.
    let filter = h
        .query_all_by(|n| n.role() == Role::TextInput)
        .map(|n| n.rect())
        .max_by(|a, b| a.top().total_cmp(&b.top()))
        .unwrap();
    let faint = h.ctx.global_style().visuals.faint_bg_color;
    let mut cards = Vec::new();
    let mut shapes: Vec<&egui::Shape> = h.output().shapes.iter().map(|c| &c.shape).collect();
    while let Some(shape) = shapes.pop() {
        match shape {
            egui::Shape::Vec(v) => shapes.extend(v.iter()),
            egui::Shape::Rect(r)
                if r.fill == faint
                    && r.corner_radius.nw == 8
                    && (r.rect.left() - filter.left()).abs() < 1.0 =>
            {
                cards.push(r.rect)
            }
            _ => {}
        }
    }
    cards.sort_by(|a, b| a.top().total_cmp(&b.top()));
    assert_eq!(cards.len(), 2, "list and size cards: {cards:?}");
    let note = drawn_text_rects(
        &h,
        "中文、日文等字元若字型中沒有，會自動以系統的 CJK 字型補字。比例字型請搭配關閉「等寬模式」。",
    );
    assert!(!note.is_empty());
    let gaps = [
        cards[0].top() - filter.bottom(),
        cards[1].top() - cards[0].bottom(),
        note[0].top() - cards[1].bottom(),
    ];
    for g in &gaps {
        assert!((g - gaps[0]).abs() <= 1.0, "{gaps:?}");
    }
    // Its size has the same reset as Options.
    h.get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some("重設編輯區字型大小"))
        .click();
    h.run_steps(2);
    match &h.state_mut().dialog {
        Some(super::Dialog::Font { size, .. }) => {
            assert_eq!(*size, crate::core::settings::DEFAULT_EDITOR_FONT_SIZE)
        }
        _ => panic!("Font dialog closed"),
    }
    h.get_by(|n| n.role() == Role::SpinButton && n.label().as_deref() == Some("大小"));
}

#[test]
fn test_sort_dialog_card_sits_evenly_and_its_choice_pill_has_the_field_fill() {
    use egui::accesskit::Role;
    let mut h = harness();
    assert!(
        h.ctx.global_style().visuals.dark_mode,
        "harness starts dark"
    );
    h.state_mut().pending.push(C::SortOptions);
    h.run_steps(3);
    let close = h
        .get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some("Close window"))
        .rect();
    let faint = h.ctx.global_style().visuals.faint_bg_color;
    let (mut title, mut card, mut rule, mut pill) = (None, None, None, None);
    let mut shapes: Vec<&egui::Shape> = h.output().shapes.iter().map(|c| &c.shape).collect();
    while let Some(shape) = shapes.pop() {
        match shape {
            egui::Shape::Vec(v) => shapes.extend(v.iter()),
            egui::Shape::Rect(r)
                if r.rect.contains_rect(close)
                    && r.rect.height() < 60.0
                    && r.corner_radius.sw == 0 =>
            {
                title = Some(r.rect)
            }
            egui::Shape::Rect(r) if r.fill == faint && r.corner_radius.nw == 8 => {
                card = Some(r.rect)
            }
            // The segmented control's track.
            egui::Shape::Rect(r) if r.corner_radius.nw == 7 => pill = Some(r.fill),
            _ => {}
        }
    }
    let (title, card) = (title.expect("title bar"), card.expect("card"));
    let mut shapes: Vec<&egui::Shape> = h.output().shapes.iter().map(|c| &c.shape).collect();
    while let Some(shape) = shapes.pop() {
        match shape {
            egui::Shape::Vec(v) => shapes.extend(v.iter()),
            // The footer's rule: a level line under the card, as wide as it.
            egui::Shape::LineSegment { points: [a, b], .. }
                if (a.y - b.y).abs() < 0.1
                    && a.y > card.bottom()
                    && (a.x - b.x).abs() > card.width() - 2.0
                    && a.x.min(b.x) < card.left() + 2.0
                    && a.x.max(b.x) > card.right() - 2.0
                    && a.x.min(b.x) > card.left() - 20.0 =>
            {
                // The nearest such line under the card.
                rule = Some(rule.map_or(a.y, |y: f32| y.min(a.y)))
            }
            _ => {}
        }
    }
    let rule = rule.expect("footer rule");
    let above = card.top() - title.bottom();
    let below = rule - card.bottom();
    assert!(
        (above - below).abs() <= 4.0,
        "above card {above}, below card {below}"
    );
    // In the dark appearance the pill is filled like the text fields, not near-black.
    assert_eq!(pill, Some(egui::Color32::from_gray(24)));
}

#[test]
fn test_compare_dialog_buttons_match_its_fields_and_paths_show_in_full() {
    use egui::accesskit::Role;
    let mut h = harness();
    h.state_mut().pending.push(C::CompareFiles);
    h.run_steps(3);
    let long = "/a/very/long/folder/name/that/does/not/fit/in/the/field/at/all/notes.txt";
    if let Some(super::Dialog::Compare { left, .. }) = &mut h.state_mut().dialog {
        *left = long.into();
    }
    h.run_steps(2);
    // The files card has a heading like the text options card below it.
    h.get_by_label("檔案");
    for side in ["左側檔案", "右側檔案"] {
        let field = h
            .get_by(|n| n.role() == Role::TextInput && n.label().as_deref() == Some(side))
            .rect();
        let buttons: Vec<egui::Rect> = h
            .query_all_by(|n| {
                n.role() == Role::Button && n.label().is_some_and(|l| l.ends_with(side))
            })
            .map(|n| n.rect())
            .collect();
        // Pick from open files and browse: one size, as tall as the field.
        assert_eq!(buttons.len(), 2, "{side}: {buttons:?}");
        assert!(
            (buttons[0].size() - buttons[1].size()).length() < 0.5,
            "{buttons:?}"
        );
        assert!(
            (buttons[0].height() - field.height()).abs() < 1.0,
            "{buttons:?} vs {field:?}"
        );
    }
    // Hovering the left field shows its full path.
    assert!(
        drawn_text_rects(&h, long).len() <= 1,
        "only the field itself before hovering"
    );
    h.get_by(|n| n.role() == Role::TextInput && n.label().as_deref() == Some("左側檔案"))
        .hover();
    h.run_steps(4);
    assert!(
        drawn_text_rects(&h, long).len() >= 2,
        "field text plus tooltip"
    );
}

#[test]
fn test_insert_numbers_heads_its_cards_names_affixes_and_offers_uppercase_for_hex_only() {
    use egui::accesskit::Role;
    let mut h = harness();
    h.state_mut().settings.numbers.format = 0;
    h.state_mut().pending.push(C::InsertNumbers);
    h.run_steps(3);
    h.get_by_label("數字");
    h.get_by_label("格式");
    // Prefix and suffix say which is which and are as wide as the number fields.
    let number = h
        .query_all_by(|n| n.role() == Role::SpinButton)
        .next()
        .unwrap()
        .rect();
    for part in ["前綴", "後綴"] {
        let field = h
            .get_by(|n| n.role() == Role::TextInput && n.label().as_deref() == Some(part))
            .rect();
        assert!(
            (field.width() - number.width()).abs() < 1.0,
            "{part}: {field:?} vs {number:?}"
        );
    }
    let suffix = h
        .get_by(|n| n.role() == Role::TextInput && n.label().as_deref() == Some("後綴"))
        .rect();
    assert!(
        (suffix.right() - number.right()).abs() < 1.0,
        "{suffix:?} vs {number:?}"
    );
    // Upper case only applies to hexadecimal.
    let upper = |h: &Harness<'static, App>| {
        h.query_by(|n| {
            n.role() == Role::Switch
                && n.label().as_deref() == Some("十六進位使用大寫")
                && n.is_disabled()
        })
        .is_some()
    };
    assert!(upper(&h), "dimmed for decimal");
    h.state_mut().settings.numbers.format = 1;
    h.run_steps(2);
    assert!(!upper(&h), "active for hexadecimal");
}

#[test]
fn test_convert_encoding_keeps_its_rows_and_converts_only_a_change() {
    use egui::accesskit::Role;
    let mut h = harness();
    h.state_mut().doc_mut().has_bom = false;
    let current = h.state_mut().doc().encoding.name().to_string();
    h.state_mut().pending.push(C::ConvertEncoding);
    h.run_steps(3);
    let convert_enabled = |h: &Harness<'static, App>| {
        h.query_by(|n| {
            n.role() == Role::Button && n.label().as_deref() == Some("轉換") && !n.is_disabled()
        })
        .is_some()
    };
    let bom_enabled = |h: &Harness<'static, App>| {
        h.query_by(|n| {
            n.role() == Role::Switch && n.label().as_deref() == Some("加入 BOM") && !n.is_disabled()
        })
        .is_some()
    };
    // Same encoding and BOM as the file: nothing to convert.
    assert!(!convert_enabled(&h));
    // The current encoding is drawn like a label, not faint like a hint.
    let weak = h.ctx.global_style().visuals.weak_text_color();
    let mut colors = Vec::new();
    let mut shapes: Vec<&egui::Shape> = h.output().shapes.iter().map(|c| &c.shape).collect();
    while let Some(shape) = shapes.pop() {
        match shape {
            egui::Shape::Vec(v) => shapes.extend(v.iter()),
            egui::Shape::Text(t) if t.galley.text() == current => {
                colors.extend(t.galley.job.sections.iter().map(|s| s.format.color))
            }
            _ => {}
        }
    }
    assert!(!colors.is_empty() && !colors.contains(&weak), "{colors:?}");
    let set = |h: &mut Harness<'static, App>, name: &str, with_bom: bool| {
        if let Some(super::Dialog::ConvertEncoding { encoding, bom }) = &mut h.state_mut().dialog {
            *encoding = name.into();
            *bom = with_bom;
        }
        h.run_steps(2);
    };
    // A BOM on the same encoding is a change.
    set(&mut h, &current, true);
    assert!(bom_enabled(&h) && convert_enabled(&h));
    // An encoding without a BOM keeps the row, dimmed, and is a change.
    set(&mut h, "Big5", true);
    assert!(
        h.query_by(|n| n.role() == Role::Switch && n.label().as_deref() == Some("加入 BOM"))
            .is_some(),
        "row kept"
    );
    assert!(!bom_enabled(&h) && convert_enabled(&h));
}

#[test]
fn test_word_count_groups_digits_and_splits_totals_from_character_types() {
    let mut h = harness();
    h.state_mut()
        .doc_mut()
        .editor
        .set_text(&"word ".repeat(1500));
    h.state_mut().doc_mut().version += 1;
    h.state_mut().pending.push(C::WordCount);
    h.run_steps(3);
    // 1500 words, shown grouped.
    assert!(!drawn_text_rects(&h, "1,500").is_empty(), "grouped count");
    assert!(
        drawn_text_rects(&h, "1500").is_empty(),
        "no ungrouped count"
    );
    // Totals first, then the character types under their own heading.
    let top = |h: &Harness<'static, App>, label: &str| h.get_by_label(label).rect().top();
    let lines = top(&h, "行數");
    let kinds = top(&h, "字元組成");
    let spaces = top(&h, "空白字元");
    assert!(top(&h, "整份文件") < lines && lines < kinds && kinds < spaces);
}

/// Font families of the painted text whose content is `text`.
fn drawn_text_families(h: &Harness<'static, App>, text: &str) -> Vec<egui::FontFamily> {
    let mut out = Vec::new();
    let mut shapes: Vec<&egui::Shape> = h.output().shapes.iter().map(|c| &c.shape).collect();
    while let Some(shape) = shapes.pop() {
        match shape {
            egui::Shape::Vec(v) => shapes.extend(v.iter()),
            egui::Shape::Text(t) if t.galley.text() == text => out.extend(
                t.galley
                    .job
                    .sections
                    .iter()
                    .map(|s| s.format.font_id.family.clone()),
            ),
            _ => {}
        }
    }
    out
}

#[test]
fn test_window_list_filters_tabs_and_shows_folders_in_the_interface_font() {
    use egui::accesskit::Role;
    let mut h = harness();
    let dir = std::env::temp_dir().join("madedit-window-list-test");
    h.state_mut().doc_mut().path = Some(dir.join("alpha.txt"));
    h.state_mut().pending.push(C::New);
    h.run_steps(2);
    h.state_mut().pending.push(C::WindowList);
    h.run_steps(3);
    let rows = |h: &Harness<'static, App>| {
        h.query_all_by(|n| {
            n.role() == Role::Button && n.label().is_some_and(|l| l.starts_with("關閉 "))
        })
        .count()
            - h.state().tabs.len()
    };
    assert_eq!(rows(&h), 2, "both tabs listed");
    // The folder is dimmed text in the interface font, not the code font.
    let folder = super::dialogs::tilde_path(&dir);
    let families = drawn_text_families(&h, &folder);
    assert!(!families.is_empty(), "folder drawn");
    assert!(
        families
            .iter()
            .all(|f| *f == egui::FontFamily::Proportional),
        "{families:?}"
    );
    // The filter has the keyboard on open and narrows the list by name.
    type_text(&mut h, "alpha");
    h.run_steps(2);
    assert_eq!(rows(&h), 1, "only alpha.txt");
    // ...and says so when nothing matches.
    type_text(&mut h, "zzz");
    h.run_steps(2);
    assert_eq!(rows(&h), 0);
    h.get_by_label("沒有符合的檔案");
}

#[test]
fn test_recent_files_marks_the_open_file_dims_missing_ones_and_closes_with_the_primary_button() {
    use egui::accesskit::Role;
    let dir = tempfile::tempdir().unwrap();
    let (open, other, gone) = (
        dir.path().join("open.txt"),
        dir.path().join("other.txt"),
        dir.path().join("gone.txt"),
    );
    std::fs::write(&open, "a").unwrap();
    std::fs::write(&other, "b").unwrap();
    let mut h = harness();
    h.state_mut().doc_mut().path = Some(open.clone());
    h.state_mut().settings.recent_files = vec![open, other, gone.clone()];
    h.state_mut().pending.push(C::RecentFilesList);
    h.run_steps(3);
    let row = |h: &Harness<'static, App>, name: &str| {
        h.get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some(name))
            .rect()
    };
    let accent_over = |h: &Harness<'static, App>, at: egui::Rect| {
        let mut shapes: Vec<&egui::Shape> = h.output().shapes.iter().map(|c| &c.shape).collect();
        let mut filled = false;
        while let Some(shape) = shapes.pop() {
            match shape {
                egui::Shape::Vec(v) => shapes.extend(v.iter()),
                egui::Shape::Rect(r) => {
                    filled |=
                        r.fill == crate::app::form::ACCENT && r.rect.contains_rect(at.shrink(1.0))
                }
                _ => {}
            }
        }
        filled
    };
    // The open tab's file is marked like the Window List's active tab; the others are not.
    assert!(accent_over(&h, row(&h, "open.txt")), "open file not marked");
    assert!(!accent_over(&h, row(&h, "other.txt")));
    assert!(!accent_over(&h, row(&h, "gone.txt")));
    // A file that no longer exists is dimmed, and its tooltip says why.
    let color = |h: &Harness<'static, App>, text: &str| {
        let mut shapes: Vec<&egui::Shape> = h.output().shapes.iter().map(|c| &c.shape).collect();
        let mut out = Vec::new();
        while let Some(shape) = shapes.pop() {
            match shape {
                egui::Shape::Vec(v) => shapes.extend(v.iter()),
                egui::Shape::Text(t) if t.galley.text() == text => out.push(t.fallback_color),
                _ => {}
            }
        }
        assert_eq!(out.len(), 1, "{text} drawn once");
        out[0]
    };
    assert_ne!(color(&h, "gone.txt"), color(&h, "other.txt"));
    h.get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some("gone.txt"))
        .hover();
    h.run_steps(4);
    let tip = format!("{}\n檔案不存在", gone.display());
    assert!(
        !drawn_text_rects(&h, &tip).is_empty(),
        "missing-file tooltip"
    );
    // The only footer action is the primary button, as in the other close-only dialogs.
    // Outside macOS the custom title bar has its own 關閉 button at the top; take the lowest.
    let close = h
        .query_all_by(|n| n.role() == Role::Button && n.label().as_deref() == Some("關閉"))
        .map(|n| n.rect())
        .max_by(|a, b| a.top().total_cmp(&b.top()))
        .unwrap();
    assert!(accent_over(&h, close), "關閉 is not a primary button");
}

#[test]
fn test_favorite_name_dialog_names_its_field_spaces_its_notes_and_clears_a_stale_error() {
    use egui::accesskit::Role;
    let field = |h: &Harness<'static, App>| {
        h.get_by(|n| n.role() == Role::TextInput && n.label().as_deref() == Some("名稱"))
            .rect()
    };
    // The card around the field: the smallest larger rect that holds it.
    let card_below = |h: &Harness<'static, App>, f: egui::Rect| {
        let mut shapes: Vec<&egui::Shape> = h.output().shapes.iter().map(|c| &c.shape).collect();
        let mut best: Option<egui::Rect> = None;
        while let Some(shape) = shapes.pop() {
            match shape {
                egui::Shape::Vec(v) => shapes.extend(v.iter()),
                egui::Shape::Rect(r)
                    if r.rect.contains_rect(f.expand(2.0))
                        && r.rect.width() < 600.0
                        && best.is_none_or(|b| r.rect.area() < b.area()) =>
                {
                    best = Some(r.rect)
                }
                _ => {}
            }
        }
        best.expect("card around the field").bottom()
    };
    let red_outline = |h: &Harness<'static, App>, f: egui::Rect| {
        let red = h.ctx.global_style().visuals.error_fg_color;
        let mut shapes: Vec<&egui::Shape> = h.output().shapes.iter().map(|c| &c.shape).collect();
        let mut found = false;
        while let Some(shape) = shapes.pop() {
            match shape {
                egui::Shape::Vec(v) => shapes.extend(v.iter()),
                egui::Shape::Rect(r) => {
                    found |= r.stroke.color == red && (r.rect.center() - f.center()).length() < 1.0
                }
                _ => {}
            }
        }
        found
    };
    // A file's note sits a section gap below the card.
    let mut h = harness();
    h.state_mut().dialog = Some(Dialog::FavoriteName {
        target: FavTarget::Item(0, 0),
        value: "My notes".into(),
        invalid: false,
    });
    h.run_steps(4);
    let f = field(&h);
    let note = drawn_text_rects(&h, "只會改變面板上顯示的名稱，不會更動磁碟上的檔案。");
    assert_eq!(note.len(), 1);
    let gap = note[0].top() - card_below(&h, f);
    assert!(gap >= crate::app::form::SECTION_GAP - 1.0, "note gap {gap}");
    // A blank group name: the error is spaced like the note and outlines the field in red...
    let mut h = harness();
    h.state_mut().dialog = Some(Dialog::FavoriteName {
        target: FavTarget::NewGroup,
        value: String::new(),
        invalid: false,
    });
    h.run_steps(4);
    h.get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some("確定"))
        .click();
    h.run_steps(3);
    let f = field(&h);
    let error = drawn_text_rects(&h, "名稱不能空白。");
    assert_eq!(error.len(), 1, "error shown");
    let gap = error[0].top() - card_below(&h, f);
    assert!(
        gap >= crate::app::form::SECTION_GAP - 1.0,
        "error gap {gap}"
    );
    assert!(red_outline(&h, f), "field not outlined in red");
    // ...until the name changes.
    h.get_by(|n| n.role() == Role::TextInput && n.label().as_deref() == Some("名稱"))
        .click();
    h.run_steps(2);
    type_text(&mut h, "Work");
    h.run_steps(2);
    assert!(
        drawn_text_rects(&h, "名稱不能空白。").is_empty(),
        "stale error"
    );
    assert!(!red_outline(&h, field(&h)), "stale red outline");
    assert!(h.state().dialog.is_some(), "dialog still open");
}

#[test]
fn test_width_dialog_converts_by_name_says_its_scope_and_cancel_keeps_the_options() {
    use egui::accesskit::Role;
    let mut h = harness();
    h.state_mut().doc_mut().editor.set_text("ＡＢ１２");
    h.state_mut().settings.width = Default::default();
    assert!(h.state().settings.width.letters && h.state().settings.width.digits);
    let open = |h: &mut Harness<'static, App>| {
        h.state_mut().pending.push(C::ToHalfWidthByOptions);
        h.run_steps(3);
    };
    let switch = |h: &mut Harness<'static, App>, name: &str| {
        h.get_by_role_and_label(Role::Switch, name).click();
        h.run_steps(2);
    };
    let convert_enabled = |h: &Harness<'static, App>| {
        h.query_by(|n| {
            n.role() == Role::Button && n.label().as_deref() == Some("轉換") && !n.is_disabled()
        })
        .is_some()
    };
    // No selection: the dialog says the whole document will change.
    open(&mut h);
    assert_eq!(
        drawn_text_rects(&h, "未選取文字，將轉換整份文件。").len(),
        1
    );
    assert!(convert_enabled(&h));
    // A switch turned off and then cancelled leaves the saved options alone.
    switch(&mut h, "英文字母");
    h.get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some("取消"))
        .click();
    h.run_steps(3);
    assert!(h.state().dialog.is_none());
    assert!(
        h.state().settings.width.letters,
        "cancel changed the options"
    );
    // With every switch off there is nothing to convert.
    open(&mut h);
    for name in ["英文字母", "數字", "符號", "空白", "日文片假名"] {
        switch(&mut h, name);
    }
    assert!(!convert_enabled(&h), "轉換 enabled with nothing to convert");
    // Digits only: Convert changes just the digits and saves the options it used.
    switch(&mut h, "數字");
    assert!(convert_enabled(&h));
    h.get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some("轉換"))
        .click();
    h.run_steps(3);
    assert!(h.state().dialog.is_none());
    assert_eq!(h.state().doc().editor.lines, vec!["ＡＢ12".to_string()]);
    let w = &h.state().settings.width;
    assert!(w.digits && !w.letters && !w.symbols && !w.space && !w.katakana);
    // With a selection, it says only the selection will change.
    h.state_mut().doc_mut().editor.select_all();
    open(&mut h);
    assert_eq!(drawn_text_rects(&h, "將轉換選取的文字。").len(), 1);
}

#[test]
fn test_sort_dialog_cancel_keeps_the_saved_options_and_sort_saves_them() {
    use egui::accesskit::Role;
    let mut h = harness();
    h.state_mut().doc_mut().editor.set_text("b\na\nc");
    h.state_mut().settings.sort = Default::default();
    let saved = format!("{:?}", h.state().settings.sort);
    let open = |h: &mut Harness<'static, App>| {
        h.state_mut().pending.push(C::SortOptions);
        h.run_steps(3);
    };
    let click = |h: &mut Harness<'static, App>, role: Role, name: &str| {
        h.get_by(|n| n.role() == role && n.label().as_deref() == Some(name))
            .click();
        h.run_steps(3);
    };
    // Changes followed by Cancel leave the saved options and the text alone.
    open(&mut h);
    click(&mut h, Role::Switch, "區分大小寫");
    click(&mut h, Role::RadioButton, "遞減");
    click(&mut h, Role::Button, "取消");
    assert!(h.state().dialog.is_none());
    assert_eq!(
        format!("{:?}", h.state().settings.sort),
        saved,
        "cancel changed the options"
    );
    assert_eq!(text(&mut h), "b\na\nc");
    // The same change followed by Sort sorts with it and keeps it for next time.
    open(&mut h);
    click(&mut h, Role::RadioButton, "遞減");
    click(&mut h, Role::Button, "排序");
    assert!(h.state().dialog.is_none());
    assert_eq!(text(&mut h), "c\nb\na");
    assert!(h.state().settings.sort.descending);
    // ...and the dialog opens with it.
    open(&mut h);
    match &h.state().dialog {
        Some(Dialog::Sort { draft }) => assert!(draft.descending),
        _ => panic!("Sort dialog not open"),
    }
}

#[test]
fn test_clear_history_lists_what_it_clears_and_has_nothing_to_do_when_empty() {
    use egui::accesskit::Role;
    let mut h = harness();
    {
        let st = &mut h.state_mut().settings;
        st.recent_files = vec!["/a/one.txt".into(), "/a/two.txt".into()];
        st.recent_finds = vec!["foo".into()];
        st.recent_replaces = vec!["bar".into(), "baz".into()];
        st.recent_dirs.clear();
        st.caret_positions.clear();
    }
    let clear_enabled = |h: &Harness<'static, App>| {
        h.query_by(|n| {
            n.role() == Role::Button && n.label().as_deref() == Some("清除") && !n.is_disabled()
        })
        .is_some()
    };
    h.state_mut().pending.push(C::PurgeHistories);
    h.run_steps(3);
    // Each kind is its own row with its count; the question no longer lists them.
    h.get_by_label("要清除以下歷史紀錄嗎？");
    for (label, count) in [
        ("最近使用的檔案", "2"),
        ("搜尋與取代", "3"),
        ("資料夾", "0"),
        ("游標位置", "0"),
    ] {
        let row = drawn_text_rects(&h, label);
        assert_eq!(row.len(), 1, "{label}");
        assert!(
            drawn_text_rects(&h, count)
                .iter()
                .any(|r| (r.center().y - row[0].center().y).abs() < 1.0),
            "{label}: no {count} on its row"
        );
    }
    assert!(drawn_text_rects(&h, "沒有可清除的歷史紀錄。").is_empty());
    assert!(clear_enabled(&h));
    h.get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some("清除"))
        .click();
    h.run_steps(3);
    assert!(h.state().dialog.is_none());
    let st = &h.state().settings;
    assert!(
        st.recent_files.is_empty() && st.recent_finds.is_empty() && st.recent_replaces.is_empty()
    );
    // With nothing left, Clear is unavailable and the dialog says why.
    h.state_mut().pending.push(C::PurgeHistories);
    h.run_steps(3);
    assert!(!clear_enabled(&h), "清除 enabled with nothing to clear");
    assert_eq!(drawn_text_rects(&h, "沒有可清除的歷史紀錄。").len(), 1);
}

#[test]
fn test_about_dialog_uses_card_rows_and_even_gaps() {
    let mut h = harness();
    h.state_mut().pending.push(C::About);
    h.run_steps(4);
    let one = |h: &Harness<'static, App>, text: &str| {
        let r = drawn_text_rects(h, text);
        assert_eq!(r.len(), 1, "{text}: {r:?}");
        r[0]
    };
    let platform = format!("{} / {}", std::env::consts::OS, std::env::consts::ARCH);
    let label = one(&h, "平台");
    let value = one(&h, &platform);
    // The card around the rows: the smallest filled rect holding the label.
    let mut shapes: Vec<&egui::Shape> = h.output().shapes.iter().map(|c| &c.shape).collect();
    let mut card: Option<egui::Rect> = None;
    let mut label_color = None;
    while let Some(shape) = shapes.pop() {
        match shape {
            egui::Shape::Vec(v) => shapes.extend(v.iter()),
            egui::Shape::Rect(r)
                if r.fill != egui::Color32::TRANSPARENT
                    && r.rect.contains_rect(label)
                    && r.rect.width() < 600.0
                    && card.is_none_or(|c| r.rect.area() < c.area()) =>
            {
                card = Some(r.rect)
            }
            egui::Shape::Text(t) if t.galley.text() == "平台" => {
                label_color = Some(t.galley.job.sections[0].format.color)
            }
            _ => {}
        }
    }
    let card = card.expect("info card");
    // A card row: label in the normal text color at the left, value level with it at the right.
    assert_eq!(
        label_color,
        Some(
            h.ctx
                .global_style()
                .visuals
                .widgets
                .inactive
                .fg_stroke
                .color
        )
    );
    assert!((value.center().y - label.center().y).abs() < 1.0);
    assert!(
        card.right() - value.right() < 20.0,
        "value {value:?} not at the right of {card:?}"
    );
    // The usual section gap above and below the card, and a gap between the two notes.
    let tagline = one(&h, "以 Rust 與 egui 重製的文字／十六進位編輯器。");
    let credit = one(
        &h,
        "原版 MadEdit 由 Alston Chen 開發。\nMadEdit-Mod 由 Minggang Li 維護，以 GPL 授權。",
    );
    let assets = one(&h, "工具列圖示、簡繁對照表與拼字字典取自原版。");
    let gap = crate::app::form::SECTION_GAP - 1.0;
    assert!(
        card.top() - tagline.bottom() >= gap,
        "{} above the card",
        card.top() - tagline.bottom()
    );
    assert!(
        credit.top() - card.bottom() >= gap,
        "{} below the card",
        credit.top() - card.bottom()
    );
    assert!(
        assets.top() - credit.bottom() >= 5.0,
        "notes {}",
        assets.top() - credit.bottom()
    );
}

#[test]
fn test_shortcuts_list_sits_in_a_card_and_headings_keep_to_their_menus() {
    let mut h = harness();
    h.state_mut().pending.push(C::KeyboardShortcuts);
    h.run_steps(4);
    let one = |h: &Harness<'static, App>, text: &str| {
        let r = drawn_text_rects(h, text);
        assert_eq!(r.len(), 1, "{text}: {r:?}");
        r[0]
    };
    let file = one(&h, "檔案");
    // Exit has a default key (Ctrl+Q) only on macOS, so elsewhere the File menu's last
    // listed row is the recent files list.
    let last_file_row = one(
        &h,
        if cfg!(target_os = "macos") {
            "結束"
        } else {
            "最近使用的檔案清單"
        },
    );
    let edit = one(&h, "編輯");
    let first_edit_row = one(&h, "復原");
    // A heading is closer to its own first row than to the menu above it.
    let above = edit.top() - last_file_row.bottom();
    let below = first_edit_row.top() - edit.bottom();
    assert!(above >= below + 6.0, "above {above}, below {below}");
    // The list is in a bordered card, like the other list dialogs.
    let stroke = h
        .ctx
        .global_style()
        .visuals
        .widgets
        .noninteractive
        .bg_stroke;
    // Not the window's own border, which holds the filter field too.
    let filter = h
        .get_by(|n| n.placeholder().as_deref() == Some("篩選"))
        .rect();
    let mut shapes: Vec<&egui::Shape> = h.output().shapes.iter().map(|c| &c.shape).collect();
    let mut card = None;
    while let Some(shape) = shapes.pop() {
        match shape {
            egui::Shape::Vec(v) => shapes.extend(v.iter()),
            egui::Shape::Rect(r)
                if r.stroke == stroke
                    && r.rect.contains_rect(file)
                    && !r.rect.intersects(filter)
                    && r.rect.height() > 200.0 =>
            {
                card = Some(r.rect)
            }
            _ => {}
        }
    }
    let card = card.expect("no card around the shortcuts list");
    assert!(card.contains_rect(first_edit_row), "{card:?}");
}

#[test]
fn test_page_setup_sets_its_notes_apart() {
    let mut h = harness();
    h.state_mut().pending.push(C::PageSetup);
    h.run_steps(4);
    let one = |h: &Harness<'static, App>, text: &str| {
        let r = drawn_text_rects(h, text);
        assert_eq!(r.len(), 1, "{text}: {r:?}");
        r[0]
    };
    let vars = one(
        &h,
        "變數：%f 檔名　%p 路徑　%n 頁碼　%s 總頁數　%d 日期　%t 時間",
    );
    let browser = one(
        &h,
        "列印時會以瀏覽器開啟排版後的頁面，紙張大小與邊界請在瀏覽器的列印對話框中設定。",
    );
    let footer_field = h.get_by(|n| n.label().as_deref() == Some("頁尾 左")).rect();
    // The variables note stands apart from the footer fields, as it is for the header too.
    let gap = vars.top() - footer_field.bottom();
    assert!(gap >= 12.0, "variables note {gap} below the footer fields");
    // The browser note leaves the usual section gap below the card.
    let mut shapes: Vec<&egui::Shape> = h.output().shapes.iter().map(|c| &c.shape).collect();
    let mut card: Option<egui::Rect> = None;
    while let Some(shape) = shapes.pop() {
        match shape {
            egui::Shape::Vec(v) => shapes.extend(v.iter()),
            egui::Shape::Rect(r)
                if r.fill != egui::Color32::TRANSPARENT
                    && r.rect.contains_rect(vars)
                    && r.rect.width() < 600.0
                    && card.is_none_or(|c| r.rect.area() < c.area()) =>
            {
                card = Some(r.rect)
            }
            _ => {}
        }
    }
    let card = card.expect("header and footer card");
    let gap = browser.top() - card.bottom();
    assert!(
        gap >= crate::app::form::SECTION_GAP - 1.0,
        "browser note {gap} below the card"
    );
}

#[test]
fn test_keys_page_keeps_shortcuts_in_the_code_font() {
    let mut h = harness();
    h.state_mut().pending.push(C::Options);
    h.run_steps(3);
    if let Some(super::Dialog::Options(st)) = &mut h.state_mut().dialog {
        st.tab = 4;
    }
    h.run_steps(3);
    let ctx = h.ctx.clone();
    let keys = h.state_mut().shortcut_text(C::New, &ctx);
    let families = drawn_text_families(&h, &keys);
    assert!(!families.is_empty(), "{keys} drawn");
    assert!(
        families.iter().all(|f| *f == egui::FontFamily::Monospace),
        "{families:?}"
    );
}

/// Painted text whose content is `text`: its rect on screen.
fn drawn_text_rects(h: &Harness<'static, App>, text: &str) -> Vec<egui::Rect> {
    let mut out = Vec::new();
    let mut shapes: Vec<&egui::Shape> = h.output().shapes.iter().map(|c| &c.shape).collect();
    while let Some(shape) = shapes.pop() {
        match shape {
            egui::Shape::Vec(v) => shapes.extend(v.iter()),
            egui::Shape::Text(t) if t.galley.text() == text => {
                out.push(t.galley.rect.translate(t.pos.to_vec2()))
            }
            _ => {}
        }
    }
    out
}

#[test]
fn test_go_to_bar_spans_the_editor_keeps_its_close_button_put_and_labels_in_full_color() {
    use egui::accesskit::Role;
    let mut h = harness();
    h.state_mut().doc_mut().editor.set_text("a\nb\nc");
    h.state_mut().pending.push(C::GoToLine);
    h.run_steps(3);
    let close = |h: &Harness<'static, App>| {
        h.get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some("關閉 (Esc)"))
            .rect()
    };
    // A full-height × at the right end of a bar as wide as the editor.
    let line = close(&h);
    assert!(
        (line.height() - 24.0).abs() < 0.5 && (line.width() - 24.0).abs() < 0.5,
        "× {line:?}"
    );
    assert!(
        line.right() > 1000.0 - 30.0,
        "× {line:?} not at the right end"
    );
    // It stays put when the label, the mode or an error changes the bar's content.
    h.state_mut().goto.by_position = true;
    h.run_steps(2);
    assert_eq!(close(&h), line, "position mode");
    h.state_mut().goto.by_position = false;
    h.state_mut().goto.error = Some("無效的數字：abc".into());
    h.run_steps(2);
    assert_eq!(close(&h), line, "with an error");
    // The label reads like the Find window's labels, not as dimmed text.
    let want = h
        .ctx
        .global_style()
        .visuals
        .widgets
        .inactive
        .fg_stroke
        .color;
    let mut shapes: Vec<&egui::Shape> = h.output().shapes.iter().map(|c| &c.shape).collect();
    let mut colors = Vec::new();
    while let Some(shape) = shapes.pop() {
        match shape {
            egui::Shape::Vec(v) => shapes.extend(v.iter()),
            egui::Shape::Text(t) if t.galley.text() == "移至行（行號 或 行:欄）" => {
                colors.push(t.galley.job.sections[0].format.color)
            }
            _ => {}
        }
    }
    assert_eq!(colors, vec![want]);
}

#[test]
fn test_go_to_position_keeps_its_controls_put_shows_the_byte_range_and_names_its_field() {
    use egui::accesskit::Role;
    let mut h = harness();
    {
        let doc = h.state_mut().doc_mut();
        doc.replace_all_text("ab\nc");
        doc.encoding = encoding_rs::UTF_8;
        doc.has_bom = false;
        doc.newline = crate::core::model::NewLineFormat::Unix;
    }
    h.state_mut().pending.push(C::GoToLine);
    h.run_steps(3);
    let chip = |h: &Harness<'static, App>| {
        h.get_by(|n| n.role() == Role::CheckBox && n.label().as_deref() == Some("依位元組位置"))
            .rect()
    };
    let field = |h: &Harness<'static, App>, name: &str| {
        h.get_by(|n| n.role() == Role::TextInput && n.label().as_deref() == Some(name))
            .rect()
    };
    // Line mode: the field is named by its label, without the format note.
    let line_field = field(&h, "移至行");
    let line_chip = chip(&h);
    // Clicking the byte switch leaves it, and the field, under the pointer.
    h.get_by(|n| n.role() == Role::CheckBox && n.label().as_deref() == Some("依位元組位置"))
        .click();
    h.run_steps(3);
    assert!(h.state().goto.by_position);
    assert_eq!(chip(&h), line_chip, "byte switch moved");
    assert_eq!(field(&h, "移至位置"), line_field, "field moved");
    // The placeholder gives the range of byte offsets, as line mode gives the line range...
    assert_eq!(drawn_text_rects(&h, "0 – 4").len(), 1, "range placeholder");
    // ...and follows edits.
    h.state_mut().doc_mut().replace_all_text("abc\nde");
    h.run_steps(3);
    assert_eq!(
        drawn_text_rects(&h, "0 – 6").len(),
        1,
        "range after an edit"
    );
}

#[test]
fn test_go_to_bar_is_inset_and_its_field_text_and_byte_switch_read_clearly() {
    use egui::accesskit::Role;
    let mut h = harness();
    h.state_mut().doc_mut().editor.set_text("a\nb\nc");
    h.state_mut().pending.push(C::GoToLine);
    h.run_steps(3);
    // The hint sits level with the field's middle, not at its top.
    let hint = drawn_text_rects(&h, "1 – 3");
    assert_eq!(hint.len(), 1, "{hint:?}");
    // The Go To field is the text input around its hint.
    let field = h
        .query_all_by(|n| n.role() == Role::TextInput)
        .map(|n| n.rect())
        .find(|r| r.contains(hint[0].left_center()))
        .expect("Go To field");
    assert!(
        (hint[0].center().y - field.center().y).abs() < 1.0,
        "hint {:?} in field {field:?}",
        hint[0]
    );
    // The bar keeps clear of the window edge: 6 points outside, 1 border, 8 inside.
    let label = drawn_text_rects(&h, "移至行（行號 或 行:欄）");
    assert_eq!(label.len(), 1, "{label:?}");
    assert!(label[0].left() >= 15.0, "label {:?}", label[0]);
    // Switched on, the byte switch is not a second solid accent button beside "Go".
    h.state_mut().goto.by_position = true;
    h.run_steps(2);
    let chip = h
        .get_by(|n| n.role() == Role::CheckBox && n.label().as_deref() == Some("依位元組位置"))
        .rect();
    let mut solid = Vec::new();
    let mut shapes: Vec<&egui::Shape> = h.output().shapes.iter().map(|c| &c.shape).collect();
    while let Some(shape) = shapes.pop() {
        match shape {
            egui::Shape::Vec(v) => shapes.extend(v.iter()),
            egui::Shape::Rect(r) if r.fill == crate::app::form::ACCENT => solid.push(r.rect),
            _ => {}
        }
    }
    assert!(
        solid.iter().all(|r| !r.intersects(chip.shrink(2.0))),
        "solid accent {solid:?} over chip {chip:?}"
    );
}

/// Font sizes of painted text whose content is `text`.
fn drawn_text_sizes(h: &Harness<'static, App>, text: &str) -> Vec<f32> {
    let mut out = Vec::new();
    let mut shapes: Vec<&egui::Shape> = h.output().shapes.iter().map(|c| &c.shape).collect();
    while let Some(shape) = shapes.pop() {
        match shape {
            egui::Shape::Vec(v) => shapes.extend(v.iter()),
            egui::Shape::Text(t) if t.galley.text() == text => {
                out.extend(t.galley.job.sections.iter().map(|s| s.format.font_id.size))
            }
            _ => {}
        }
    }
    out
}

#[test]
fn test_about_dialog_keeps_its_buttons_still_and_its_values_one_size() {
    use egui::accesskit::Role;
    let mut h = harness();
    h.state_mut().pending.push(C::About);
    h.run_steps(3);
    let button = |h: &Harness<'static, App>, label: &str| {
        h.get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some(label))
            .rect()
    };
    let keys = button(&h, "鍵盤快捷鍵");
    let copy = button(&h, "複製資訊");
    h.get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some("複製資訊"))
        .click();
    h.run_steps(2);
    // "Copied" takes the same width, so the Keyboard Shortcuts button does not move.
    assert_eq!(button(&h, "已複製"), copy);
    assert_eq!(button(&h, "鍵盤快捷鍵"), keys);
    // Every value in the info card is body text, the settings path included.
    let platform = format!("{} / {}", std::env::consts::OS, std::env::consts::ARCH);
    let body = drawn_text_sizes(&h, &platform)[0];
    let path = crate::core::settings::Settings::path()
        .map(|p| super::dialogs::tilde_path(&p))
        .unwrap_or_else(|| "—".into());
    let sizes = drawn_text_sizes(&h, &path);
    assert!(!sizes.is_empty(), "settings path {path:?}");
    assert!(
        sizes.iter().all(|s| (s - body).abs() < 0.01),
        "{sizes:?} vs {body}"
    );
    // The credit puts one sentence per line, so a wrap never strands part of one, such as
    // "(GPL)" alone on a line.
    h.get_by_label(
        "原版 MadEdit 由 Alston Chen 開發。\nMadEdit-Mod 由 Minggang Li 維護，以 GPL 授權。",
    );
    // Translations break between their sentences too, not at a literal "\n".
    h.state_mut().settings.ui_language = crate::core::settings::UiLanguage::En;
    h.run_steps(3);
    h.get_by_label(
        "The original MadEdit was created by Alston Chen.\nMadEdit-Mod is maintained by Minggang Li (GPL).",
    );
}

#[test]
fn test_shortcut_rows_center_their_key_caps_and_the_columns_stay_apart() {
    let mut h = harness();
    h.state_mut().pending.push(C::KeyboardShortcuts);
    h.run_steps(4);
    let one = |h: &Harness<'static, App>, text: &str| {
        let rects = drawn_text_rects(h, text);
        assert_eq!(rects.len(), 1, "{text}: {rects:?}");
        rects[0]
    };
    // The striped row backgrounds of the list.
    let mut stripes = Vec::new();
    let mut caps = Vec::new();
    let mut shapes: Vec<&egui::Shape> = h.output().shapes.iter().map(|c| &c.shape).collect();
    while let Some(shape) = shapes.pop() {
        match shape {
            egui::Shape::Vec(v) => shapes.extend(v.iter()),
            egui::Shape::Rect(r) if r.stroke.width == 0.0 && r.rect.width() > 200.0 => {
                stripes.push(r.rect)
            }
            egui::Shape::Rect(r) if r.stroke.width > 0.0 && r.rect.height() < 30.0 => {
                caps.push(r.rect)
            }
            _ => {}
        }
    }
    let row_of = |text: egui::Rect| {
        *stripes
            .iter()
            .find(|s| s.y_range().contains(text.center().y) && s.x_range().contains(text.left()))
            .unwrap_or_else(|| panic!("no stripe at {text:?}"))
    };
    let cap_of = |text: egui::Rect| {
        *caps
            .iter()
            .find(|c| c.contains(text.center()))
            .unwrap_or_else(|| panic!("no key cap at {text:?}"))
    };
    // A striped one-key row: the cap sits in its middle, level with the command name, and
    // the name keeps clear of the stripe's left edge.
    let name = one(&h, "開啟舊檔");
    let cap = cap_of(one(&h, "Ctrl+O"));
    let row = row_of(name);
    assert!(
        (name.center().y - cap.center().y).abs() < 0.5,
        "{name:?} vs {cap:?}"
    );
    assert!(
        ((cap.top() - row.top()) - (row.bottom() - cap.bottom())).abs() < 1.0,
        "cap {cap:?} in row {row:?}"
    );
    assert!(name.left() - row.left() >= 5.0, "{name:?} in {row:?}");
    // Several keys: every cap stays inside the row, with room above the first and below the
    // last, and the name is level with the first.
    let name = one(&h, "放大字型");
    let row = row_of(name);
    let first = cap_of(one(&h, "Ctrl+Plus"));
    let last = cap_of(one(&h, "Ctrl+Equals"));
    assert!(
        (name.center().y - first.center().y).abs() < 0.5,
        "{name:?} vs {first:?}"
    );
    assert!(first.top() - row.top() >= 3.0, "{first:?} in {row:?}");
    assert!(row.bottom() - last.bottom() >= 3.0, "{last:?} in {row:?}");
    // The two columns keep a clear gap between their stripes.
    let left = row_of(one(&h, "開啟舊檔"));
    let right = row_of(one(&h, "全螢幕模式"));
    assert!(right.left() - left.right() >= 12.0, "{left:?} | {right:?}");
}

#[test]
fn test_list_remove_buttons_are_row_height_and_frameless() {
    use egui::accesskit::Role;
    let mut h = harness();
    // Every remove/close × named `prefix …`: as tall as a dialog control, and drawn without
    // a button frame (no filled or outlined rect around the glyph while idle).
    let check = |h: &Harness<'static, App>, prefix: &str, what: &str| {
        let rects: Vec<egui::Rect> = dialog(h)
            .query_all_by(|n| {
                n.role() == Role::Button && n.label().is_some_and(|l| l.starts_with(prefix))
            })
            .map(|n| n.rect())
            .collect();
        assert!(!rects.is_empty(), "{what}");
        let mut frames = Vec::new();
        let mut shapes: Vec<&egui::Shape> = h.output().shapes.iter().map(|c| &c.shape).collect();
        while let Some(shape) = shapes.pop() {
            match shape {
                egui::Shape::Vec(v) => shapes.extend(v.iter()),
                egui::Shape::Rect(r)
                    if rects
                        .iter()
                        .any(|b| b.contains_rect(r.rect.shrink(0.5)) && r.rect.width() > 4.0) =>
                {
                    frames.push(r.rect)
                }
                _ => {}
            }
        }
        for rect in &rects {
            assert!((rect.height() - 26.0).abs() < 0.5, "{what}: {rect:?}");
        }
        assert_eq!(frames, Vec::<egui::Rect>::new(), "{what}: framed");
    };
    // Window List: one close button per tab.
    h.state_mut().pending.push(C::New);
    h.run_steps(3);
    h.state_mut().pending.push(C::WindowList);
    h.run_steps(3);
    check(&h, "關閉 ", "Window List");
    h.state_mut().dialog = None;
    h.run_steps(2);
    // Options: a shortcut's remove button on the Keys page and a word's on the spelling page.
    h.state_mut().settings.personal_dictionary = vec!["madedit".into()];
    let save = super::commands::plain_label(&h.state_mut().cmd_text(C::Save));
    h.state_mut().pending.push(C::Options);
    h.run_steps(3);
    h.key_press(egui::Key::F1);
    h.run_steps(3);
    dialog(&h)
        .get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some(save.as_str()))
        .click();
    h.run_steps(3);
    check(&h, "移除 ", "Keys page");
    h.get_by(|n| n.role() == Role::Tab && n.label().as_deref() == Some("拼字檢查"))
        .click();
    h.run_steps(3);
    check(&h, "移除 madedit", "spelling page");
}

#[test]
fn test_temp_macro_editor_takes_focus_and_typing_on_open() {
    let mut h = harness();
    h.state_mut().pending.push(C::RunTempMacro);
    h.run_steps(3);
    // The script box has the keyboard as soon as the dialog opens.
    assert!(h.ctx.memory(|m| m.focused()).is_some(), "nothing focused");
    let script = |h: &Harness<'static, App>| match &h.state().dialog {
        Some(Dialog::TempMacro { script, .. }) => script.clone(),
        other => panic!("{:?}", other.is_some()),
    };
    // Typing replaces nothing and lands in the box; plain Enter breaks the line there
    // instead of running the macro.
    h.key_press(egui::Key::End);
    h.event(egui::Event::Text("x".into()));
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    assert_eq!(script(&h), "[]x\n");
    assert!(matches!(h.state().dialog, Some(Dialog::TempMacro { .. })));
    // A script that does not parse keeps the dialog open and outlines the box in red.
    h.state_mut().dialog = Some(Dialog::TempMacro {
        script: "not json".into(),
        error: None,
    });
    h.run_steps(2);
    h.get_by(|n| n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("執行"))
        .click();
    h.run_steps(3);
    assert!(matches!(
        h.state().dialog,
        Some(Dialog::TempMacro { error: Some(_), .. })
    ));
    let error = h.ctx.global_style().visuals.error_fg_color;
    let mut red = false;
    let mut shapes: Vec<&egui::Shape> = h.output().shapes.iter().map(|c| &c.shape).collect();
    while let Some(shape) = shapes.pop() {
        match shape {
            egui::Shape::Vec(v) => shapes.extend(v.iter()),
            egui::Shape::Rect(r) => red |= r.stroke.color == error && r.rect.height() > 100.0,
            _ => {}
        }
    }
    assert!(red, "no red outline around the script box");
}

#[test]
fn test_find_in_files_results_mark_clipped_lines_and_close_like_other_panels() {
    use egui::accesskit::Role;
    let dir = std::env::temp_dir().join(format!("madedit-fif-clip-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let _cleanup = TempDir(dir.clone());
    let file = dir.join("long.txt");
    // A match whose line runs well past the default 100-character excerpt.
    std::fs::write(
        &file,
        format!("needle {}\nneedle short\n", "word ".repeat(40)),
    )
    .unwrap();
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size([1000.0, 700.0])
        .build_eframe(|cc| {
            App::with_settings(cc, vec![file.clone()], None, quiet_settings(), None)
        });
    h.state_mut().settings.find_in_files.opened_files_only = true;
    h.run_steps(3);
    h.state_mut().start_find_in_files("needle".into(), None);
    for _ in 0..200 {
        h.run_steps(1);
        if !h.state_mut().fif.running {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    h.run_steps(2);
    assert_eq!(h.state_mut().fif.results.len(), 2);
    // The clipped line ends with "…"; the short one does not.
    let mut ends = Vec::new();
    let mut shapes: Vec<&egui::Shape> = h.output().shapes.iter().map(|c| &c.shape).collect();
    while let Some(shape) = shapes.pop() {
        match shape {
            egui::Shape::Vec(v) => shapes.extend(v.iter()),
            egui::Shape::Text(t) if t.galley.text().starts_with("needle") => {
                ends.push(t.galley.text().ends_with('…'))
            }
            _ => {}
        }
    }
    ends.sort();
    assert_eq!(ends, [false, true]);
    // The panel's close button is the shared ×: it turns red under the pointer, like the
    // find window's and the lists' close buttons.
    h.get_by(|n| {
        n.role() == Role::Button
            && n.label().as_deref() == Some("關閉")
            && n.raw_bounds().is_some_and(|r| r.y0 > 300.0)
    })
    .hover();
    h.run_steps(2);
    let mut red = false;
    let mut shapes: Vec<&egui::Shape> = h.output().shapes.iter().map(|c| &c.shape).collect();
    while let Some(shape) = shapes.pop() {
        match shape {
            egui::Shape::Vec(v) => shapes.extend(v.iter()),
            egui::Shape::Text(t) if t.galley.text() == "×" => {
                let section = t.galley.job.sections.first().map(|s| s.format.color);
                red |= [Some(t.fallback_color), section, t.override_text_color]
                    .contains(&Some(crate::app::form::REMOVE_HOVER));
            }
            _ => {}
        }
    }
    assert!(red, "the hovered close × is not red");
}

/// The editor context menu takes keyboard focus while open and must hand it back when
/// it closes: with no prior left click, Select All from the menu followed by Delete
/// must still edit the document.
#[test]
fn test_editor_context_menu_select_all_keeps_keyboard_focus() {
    let mut h = harness();
    h.state_mut().doc_mut().editor.set_text("abc\ndef");
    // set_text bypasses the edit path, so drop the stale line layout cache (as after opening a file).
    h.state_mut().tabs[0].view.clear_frame_layout();
    h.run_steps(2);
    {
        let st = h.state();
        assert_eq!(
            st.doc().editor.lines,
            vec!["abc".to_string(), "def".to_string()]
        );
        assert_eq!(st.active, 0, "active tab index");
    }
    let rect = h.state().tabs[0].view.text_rect;
    assert!(rect.width() > 0.0, "editor laid out");
    let inside = egui::pos2(rect.left() + 30.0, rect.top() + 10.0);
    // Deliberately no left click first: this is the path where the keyboard stopped working.
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: inside,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    h.run_steps(2);
    assert!(
        h.query_all_by(|n| n.label().is_some_and(|l| l.contains("全選")))
            .next()
            .is_some(),
        "right click opens the editor context menu"
    );
    h.get_by(|n| {
        n.role() == egui::accesskit::Role::Button && n.label().is_some_and(|l| l.contains("全選"))
    })
    .click();
    h.run_steps(3);
    assert!(
        !h.state().doc().editor.selection.is_empty(),
        "context-menu Select All must select the whole document"
    );
    // Focus is back in the editor, so Delete removes the selection.
    for pressed in [true, false] {
        h.event(Event::Key {
            key: Key::Delete,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
    }
    h.run_steps(3);
    assert!(
        h.state().doc().text().is_empty(),
        "Delete must work after a context-menu Select All"
    );
}

/// Closing the editor context menu by clicking another text field (here the title bar's/// quick search) must leave keyboard focus in that field instead of pulling it back
/// into the editor, where the typed text would land in the document.
#[test]
fn test_editor_context_menu_closed_by_another_field_keeps_that_fields_focus() {
    let mut h = harness();
    h.state_mut().doc_mut().editor.set_text("abc");
    h.state_mut().tabs[0].view.clear_frame_layout();
    h.run_steps(2);
    let editor = h.state().tabs[0].view.text_rect;
    let field_pos = h
        .query_all_by(|n| n.role() == egui::accesskit::Role::TextInput)
        .next()
        .map(|n| n.rect().center())
        .expect("quick search field");
    let click = |h: &mut Harness<'static, App>, pos: egui::Pos2, button| {
        h.event(Event::PointerMoved(pos));
        for pressed in [true, false] {
            h.event(Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
        h.run_steps(3);
    };
    let menu_open = |h: &Harness<'static, App>| {
        h.query_all_by(|n| n.label().is_some_and(|l| l.contains("全選")))
            .next()
            .is_some()
    };
    click(
        &mut h,
        egui::pos2(editor.left() + 30.0, editor.top() + 10.0),
        egui::PointerButton::Secondary,
    );
    assert!(menu_open(&h), "right click opens the editor context menu");
    click(&mut h, field_pos, egui::PointerButton::Primary);
    assert!(!menu_open(&h), "clicking the field closes the menu");
    type_text(&mut h, "zz");
    assert_eq!(
        h.state().doc().text(),
        "abc",
        "text typed into the quick search field must not reach the editor"
    );
}

/// 頁籤溢出時不再顯示橫向捲軸，右端「頁籤管理」按鈕彈出全部分頁清單（停靠欄「打開」
/// 列表同構）：切換與用 × 關閉都不收起清單（輪番切換／連續關閉），點清單外面才收起。
#[test]
fn test_editor_tab_strip_overflow_menu_lists_and_activates_tabs() {
    use egui::accesskit::Role;
    let dir = std::env::temp_dir().join(format!("madedit-ui-tabmenu-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut paths = Vec::new();
    for i in 0..12 {
        let p = dir.join(format!("overflow-tab-{i:02}-with-a-long-name.txt"));
        std::fs::write(&p, format!("content {i}")).unwrap();
        paths.push(p);
    }
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_pixels_per_point(1.0)
        .with_size([1000.0, 700.0])
        .build_eframe(|cc| App::with_settings(cc, paths.clone(), None, quiet_settings(), None));
    h.state_mut().settings.ui_language = crate::core::settings::UiLanguage::ZhTw;
    h.run_steps(3);
    assert_eq!(h.state().tabs.len(), 12, "前置：12 個分頁");
    // 右端「頁籤管理」按鈕（方框顯示分頁數）開啟分頁清單
    h.get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some("頁籤管理"))
        .click();
    h.run_steps(3);
    // 清單列出全部分頁；點選一個非當前分頁即切換
    let target = "overflow-tab-03-with-a-long-name.txt";
    h.get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some(target))
        .click();
    h.run_steps(3);
    assert_eq!(
        h.state().doc().display_name(),
        target,
        "the popup list activates the picked tab"
    );
    // 清單仍開著：行節點還查得到（輪番切換不收起）
    h.get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some(target));
    // hover 另一列出現行尾 ×，點它關閉該分頁：清單仍要開著（連續關閉）
    let victim = "overflow-tab-05-with-a-long-name.txt";
    let row = h.get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some(victim));
    let row_rect = row.rect();
    row.hover();
    h.run_steps(2);
    // 目前選中行也常顯一個 ×，只認 victim 行矩形內的那顆
    h.get_by(|n| {
        n.role() == Role::Button
            && n.label().as_deref() == Some("關閉此分頁")
            && n.raw_bounds().is_some_and(|r| {
                if !(r.x0.is_finite() && r.x1.is_finite() && r.y0.is_finite() && r.y1.is_finite()) {
                    return false;
                }
                let cx = ((r.x0 + r.x1) / 2.0) as f32;
                let cy = ((r.y0 + r.y1) / 2.0) as f32;
                row_rect.contains(egui::pos2(cx, cy))
            })
    })
    .click();
    h.run_steps(3);
    assert_eq!(h.state().tabs.len(), 11, "the row's × closes that tab");
    h.get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some(target));
    // Esc（與點清單外面同為 popup 的關閉途徑）才收起清單：行節點消失
    for pressed in [true, false] {
        h.event(Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
    }
    h.run_steps(3);
    assert!(
        !h.query_all_by(|n| n.role() == Role::Button && n.label().as_deref() == Some(target))
            .next()
            .is_some(),
        "clicking outside the list closes it"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 視窗壓得比清單還窄時，清單寬度要跟著視窗收窄；hover 進清單不得崩潰。
#[test]
fn test_editor_tab_list_survives_a_window_narrower_than_the_list() {
    use egui::accesskit::Role;
    let dir = std::env::temp_dir().join(format!("madedit-ui-tabnarrow-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut paths = Vec::new();
    for i in 0..12 {
        let p = dir.join(format!("overflow-tab-{i:02}-with-a-long-name.txt"));
        std::fs::write(&p, format!("content {i}")).unwrap();
        paths.push(p);
    }
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_pixels_per_point(1.0)
        // 故意比清單（320px）還窄
        .with_size([260.0, 700.0])
        .build_eframe(|cc| App::with_settings(cc, paths.clone(), None, quiet_settings(), None));
    h.state_mut().settings.ui_language = crate::core::settings::UiLanguage::ZhTw;
    h.run_steps(3);
    h.get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some("頁籤管理"))
        .click();
    h.run_steps(3);
    // hover 進清單（重現崩潰路徑）
    let row = h.get_by(|n| {
        n.role() == Role::Button
            && n.label().as_deref() == Some("overflow-tab-03-with-a-long-name.txt")
    });
    row.hover();
    h.run_steps(3);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 臨時重現：正常寬度開清單 → 拖窄視窗 → hover 進清單（真實崩潰路徑）。
#[test]
fn tmp_repro_shrink_while_list_open() {
    use egui::accesskit::Role;
    let dir = std::env::temp_dir().join(format!("madedit-ui-tabshrink-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut paths = Vec::new();
    for i in 0..12 {
        let p = dir.join(format!("overflow-tab-{i:02}-with-a-long-name.txt"));
        std::fs::write(&p, format!("content {i}")).unwrap();
        paths.push(p);
    }
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_pixels_per_point(1.0)
        .with_size([1000.0, 700.0])
        .build_eframe(|cc| App::with_settings(cc, paths.clone(), None, quiet_settings(), None));
    h.state_mut().settings.ui_language = crate::core::settings::UiLanguage::ZhTw;
    h.run_steps(3);
    h.get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some("頁籤管理"))
        .click();
    h.run_steps(3);
    // 拖窄視窗（低於清單寬度），清單保持開著
    h.set_size(egui::vec2(260.0, 700.0));
    h.run_steps(3);
    // hover 進清單
    h.get_by(|n| {
        n.role() == Role::Button
            && n.label().as_deref() == Some("overflow-tab-03-with-a-long-name.txt")
    })
    .hover();
    h.run_steps(3);
    let _ = std::fs::remove_dir_all(&dir);
}

// ── Find / Replace end-to-end (direct App calls) ─────────────────────────────
// Drive `find_next` / `replace_once` / `replace_all` directly, the way the menu
// commands do, and assert on the document, selection, active tab and fold state.
// Group C (`test_find_e2e_regex_*`) is the long-lived regex-dialect baseline: it pins
// one representative behaviour per syntax element of the Unix, Perl and UltraEdit
// dialects. 46 tests. Run the whole set with:
//   cargo test --locked app::ui_tests::test_find_e2e_

use crate::core::editor::TextPosition;
use crate::core::search::RegexFlavor;
use crate::core::settings::SearchScope;

/// Reset the active document to `doc`, park the caret at (0,0) and open the find
/// window (Find page) with `query`. Literal-search options are reset to defaults
/// first so every test starts from the same known state.
fn find_setup(h: &mut Harness<'static, App>, doc: &str, query: &str) {
    let s = h.state_mut();
    (
        s.settings.search_match_case,
        s.settings.search_whole_word,
        s.settings.search_regex,
    ) = (false, false, false);
    s.settings.search_scope = SearchScope::CurrentFile;
    s.settings.search_wrap_around = true;
    s.settings.find_filter_lines = false;
    s.doc_mut().editor.set_text(doc);
    s.doc_mut().version += 1;
    s.doc_mut()
        .editor
        .select_range(TextPosition::new(0, 0), TextPosition::new(0, 0));
    s.find.query = query.into();
    s.find.replacement.clear();
    s.find.hex = false;
    s.find.replace = false;
    s.find.info = None;
    s.find.visible = true;
    h.run_steps(2);
}

/// Select `s..e` the way a user selection does: the range plus the user-selection flag
/// so that the find window's scope resets from it (the range itself is armed only by
/// the next search).
fn user_select(h: &mut Harness<'static, App>, s: TextPosition, e: TextPosition) {
    h.state_mut().doc_mut().editor.select_range(s, e);
    h.state_mut().tab_mut().view.user_selected = true;
}

/// Turn regex search on with `flavor`.
fn set_regex(h: &mut Harness<'static, App>, flavor: RegexFlavor) {
    let s = h.state_mut();
    s.settings.search_regex = true;
    s.settings.search_regex_flavor = flavor;
}

/// Open a second document tab with known `text` (the route `new_document` uses).
fn second_tab(h: &mut Harness<'static, App>, text: &str) {
    h.state_mut().new_document();
    h.state_mut().doc_mut().editor.set_text(text);
    h.state_mut().doc_mut().version += 1;
}

/// A Perl pattern that exceeds the backtracking limit on a line of `a`s is reported as an
/// error by Find, the live count and Replace All, and no document is changed by it.
#[test]
fn test_find_e2e_match_limit_is_reported_and_replaces_nothing() {
    use crate::core::settings::SearchScope;
    let failing = "a".repeat(40);
    let mut h = harness();
    replace_tab(&mut h, "ab", r"((?=a)a+)+b", "X");
    second_tab(&mut h, &failing);
    set_regex(&mut h, RegexFlavor::Perl);
    // The live count fails once and caches the failure instead of hanging every frame.
    h.run_steps(3);
    let limit_text = "正規表達式過於複雜，無法完成比對";
    assert_eq!(
        h.state().find.live.error,
        Some(crate::core::search::SearchError::MatchLimit)
    );
    assert!(h.state().find.live.regex.is_none());

    // Find Next reports the error, not "not found".
    assert!(!h.state_mut().find_next(false));
    let info = h.state().find.info.clone().unwrap_or_default();
    assert!(info.starts_with(limit_text), "{info}");

    // Replace All in the current file changes nothing and shows no count.
    h.state_mut().replace_all();
    assert_eq!(text(&mut h), failing);
    assert!(!h.state().doc().can_undo());
    let info = h.state().find.info.clone().unwrap_or_default();
    assert!(info.starts_with(limit_text), "{info}");

    // Replace on a selected line and Replace All in the "Selected text" scope change
    // nothing either, and the user's selection stays where it was.
    let (s, e) = (TextPosition::new(0, 0), TextPosition::new(0, 40));
    for scope in [SearchScope::CurrentFile, SearchScope::Selection] {
        h.state_mut().settings.search_scope = scope;
        h.state_mut().find.info = None;
        user_select(&mut h, s, e);
        if scope == SearchScope::Selection {
            h.state_mut().replace_all();
        } else {
            h.state_mut().replace_once();
        }
        assert_eq!(text(&mut h), failing, "{scope:?}");
        assert!(!h.state().doc().can_undo(), "{scope:?}");
        let sel = h.state().doc().editor.selection;
        assert_eq!((sel.start(), sel.end()), (s, e), "{scope:?}");
        let info = h.state().find.info.clone().unwrap_or_default();
        assert!(info.starts_with(limit_text), "{scope:?}: {info}");
    }

    // All open files: the first tab is replaced, the failing one is left untouched and the
    // message says where the replacement stopped.
    h.state_mut().settings.search_scope = SearchScope::AllOpenFiles;
    h.state_mut().replace_all();
    assert_eq!(text(&mut h), failing);
    assert!(!h.state().doc().can_undo());
    assert_eq!(h.state().tabs[0].doc.editor.lines, vec!["X"]);
    let info = h.state().find.info.clone().unwrap_or_default();
    assert!(info.starts_with(limit_text), "{info}");
    assert!(info.ends_with("已在 1 個檔案取代 1 處後停止"), "{info}");
}

/// Find in Files reports a file whose matching hits the backtracking limit instead of
/// listing it as matchless, and never writes it; the other files are still searched and
/// replaced.
#[test]
fn test_find_in_files_skips_a_file_that_hits_the_match_limit() {
    use egui::accesskit::Role;
    let dir = std::env::temp_dir().join(format!("madedit_ui_fif_limit_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let failing = format!("{}\n", "a".repeat(40));
    std::fs::write(dir.join("fail.txt"), &failing).unwrap();
    std::fs::write(dir.join("ok.txt"), "ab\n").unwrap();

    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size([1000.0, 700.0])
        .build_eframe(|cc| App::new(cc, vec![], None));
    // Labels are matched in Traditional Chinese, whatever the machine's locale
    h.state_mut().settings.ui_language = crate::core::settings::UiLanguage::ZhTw;
    h.run_steps(3);
    set_regex(&mut h, RegexFlavor::Perl);
    let run = |h: &mut Harness<'_, App>, replace: Option<&str>| {
        let opts = &mut h.state_mut().settings.find_in_files;
        opts.directory = dir.to_string_lossy().into_owned();
        opts.opened_files_only = false;
        opts.file_filter = "*.txt".into();
        opts.exclude_filter.clear();
        h.state_mut()
            .start_find_in_files(r"((?=a)a+)+b".into(), replace.map(str::to_owned));
        for _ in 0..200 {
            h.run_steps(1);
            if !h.state_mut().fif.running {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        h.run_steps(2);
    };
    let has = |h: &Harness<'_, App>, name: &str| {
        h.query_all_by(|n| n.role() == Role::Button && n.label().as_deref() == Some(name))
            .count()
            > 0
    };
    let skipped = "fail.txt: 略過：正規表達式對此檔案過於複雜";

    run(&mut h, None);
    assert!(has(&h, "ok.txt (1)"));
    assert!(has(&h, skipped));

    run(&mut h, Some("X"));
    assert!(has(&h, "ok.txt: 已取代 1 處"));
    assert!(has(&h, skipped));
    assert_eq!(
        std::fs::read(dir.join("fail.txt")).unwrap(),
        failing.as_bytes()
    );
    assert_eq!(std::fs::read(dir.join("ok.txt")).unwrap(), b"X\n");
    let _ = std::fs::remove_dir_all(&dir);
}

// ── Group A: basic find, current file ────────────────────────────────────────

/// Find Next walks the three matches in order; with wrap off a fourth call fails.
#[test]
fn test_find_e2e_basic_next_selects_each_match_in_order() {
    let mut h = harness();
    find_setup(&mut h, "ab ab ab", "ab");
    h.state_mut().settings.search_wrap_around = false;
    for col in [0, 3, 6] {
        assert!(h.state_mut().find_next(false));
        assert_eq!(
            h.state().doc().editor.selection.start(),
            TextPosition::new(0, col)
        );
        assert_eq!(
            h.state().doc().editor.selection.end(),
            TextPosition::new(0, col + 2)
        );
    }
    assert!(!h.state_mut().find_next(false), "wrap off: no 4th match");
}

/// Find Previous walks the same matches backwards.
#[test]
fn test_find_e2e_basic_previous_walks_backwards() {
    let mut h = harness();
    find_setup(&mut h, "ab ab ab", "ab");
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 0)
    );
    for col in [6, 3, 0] {
        assert!(h.state_mut().find_next(true));
        assert_eq!(
            h.state().doc().editor.selection.start(),
            TextPosition::new(0, col)
        );
        assert_eq!(
            h.state().doc().editor.selection.end(),
            TextPosition::new(0, col + 2)
        );
    }
}

/// With wrap on the search continues from the top; with wrap off it reports failure.
#[test]
fn test_find_e2e_basic_wrap_around_on_and_off() {
    let mut h = harness();
    find_setup(&mut h, "ab x ab", "ab");
    h.state_mut().settings.search_wrap_around = true;
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 0)
    );
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 5)
    );
    assert!(h.state_mut().find_next(false), "wrap: back to the first");
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 0)
    );
    // Same walk with wrap off: the search ends after the last match.
    h.state_mut().settings.search_wrap_around = false;
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 5)
    );
    assert!(!h.state_mut().find_next(false));
}

/// Case-sensitive finds only "Foo"; insensitive finds both (live total 2).
#[test]
fn test_find_e2e_basic_match_case_option() {
    let mut h = harness();
    find_setup(&mut h, "Foo foo", "Foo");
    h.state_mut().settings.search_match_case = true;
    h.run_steps(2);
    assert_eq!(h.state().find.live.total, 1);
    assert!(h.state_mut().find_next(false));
    assert_eq!(h.state().doc().editor.selected_text(), "Foo");
    h.state_mut().settings.search_match_case = false;
    h.run_steps(2);
    assert_eq!(h.state().find.live.total, 2);
}

/// Whole-word `$picked` (literal mode, non-word edges) finds only the first word.
#[test]
fn test_find_e2e_basic_whole_word_including_non_word_edges() {
    let mut h = harness();
    find_setup(&mut h, "$picked $skipped picked", "$picked");
    h.state_mut().settings.search_whole_word = true;
    h.run_steps(2);
    assert_eq!(h.state().find.live.total, 1, "only the leading $picked");
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 0)
    );
    assert_eq!(
        h.state().doc().editor.selection.end(),
        TextPosition::new(0, 7)
    );
}

/// An empty query is a no-op: find_next returns false and the selection stays.
#[test]
fn test_find_e2e_basic_empty_query_does_nothing() {
    let mut h = harness();
    find_setup(&mut h, "ab ab", "");
    h.state_mut()
        .doc_mut()
        .editor
        .select_range(TextPosition::new(0, 1), TextPosition::new(0, 2));
    assert!(!h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 1)
    );
    assert_eq!(
        h.state().doc().editor.selection.end(),
        TextPosition::new(0, 2)
    );
}

/// A search without a match reports "找不到" in find.info and the status bar.
#[test]
fn test_find_e2e_basic_no_match_reports_not_found() {
    let mut h = harness();
    find_setup(&mut h, "ab ab", "zzz");
    assert!(!h.state_mut().find_next(false));
    let info = h.state().find.info.clone();
    assert!(info.is_some(), "find.info must be set");
    assert!(info.unwrap().contains("找不到"));
    let status = h.state().status.clone();
    assert!(status.is_some(), "the status bar must be set");
    assert!(status.unwrap().0.contains("找不到"));
}

/// Hex query "61 62" finds the bytes of "ab" on a text document.
#[test]
fn test_find_e2e_basic_hex_query_finds_bytes() {
    let mut h = harness();
    find_setup(&mut h, "ab cd", "61 62");
    h.state_mut().find.hex = true;
    assert!(h.state_mut().find_next(false));
    assert_eq!(h.state().doc().editor.selected_text(), "ab");
}

// ── Group B: scope ───────────────────────────────────────────────────────────

/// Selection scope stays inside the selection and wraps inside it.
#[test]
fn test_find_e2e_scope_selection_stays_inside_and_wraps_inside() {
    let mut h = harness();
    find_setup(&mut h, "x ab\nab\nab x", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    user_select(&mut h, TextPosition::new(1, 0), TextPosition::new(2, 4));
    h.state_mut().settings.search_wrap_around = true;
    for (l, c) in [(1, 0), (2, 0), (1, 0)] {
        assert!(h.state_mut().find_next(false));
        assert_eq!(
            h.state().doc().editor.selection.start(),
            TextPosition::new(l, c)
        );
    }
    // Nothing outside the selection was ever selected.
    assert_ne!(h.state().doc().editor.selection.start().line, 0);
}

/// Selection scope with no range (an empty selection, none pending) reports
/// NOT FOUND — it never falls back to the whole file.
#[test]
fn test_find_e2e_scope_selection_without_selection_reports_not_found() {
    let mut h = harness();
    find_setup(&mut h, "x ab\nab", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    let before = h.state().doc().editor.selection.clone();
    assert!(
        !h.state_mut().find_next(false),
        "no range: not found, no whole-file fallback"
    );
    assert_eq!(
        h.state().doc().editor.selection,
        before,
        "the selection is untouched"
    );
    assert!(h.state().find.selection_scope.is_none());
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
    assert!(
        matches!(h.state().confirm, Some(Confirm::Message { .. })),
        "the message box reports the miss"
    );
    h.state_mut().confirm = None;
}

/// Selection scope backwards finds the last match inside, then the one before.
#[test]
fn test_find_e2e_scope_selection_backward() {
    let mut h = harness();
    find_setup(&mut h, "x ab\nab\nab x", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    user_select(&mut h, TextPosition::new(1, 0), TextPosition::new(2, 4));
    h.state_mut().settings.search_wrap_around = true;
    assert!(h.state_mut().find_next(true));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(2, 0),
        "the last match inside the selection"
    );
    assert!(h.state_mut().find_next(true));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(1, 0)
    );
}

/// All-open-files scope forward switches to the tab that has the match.
#[test]
fn test_find_e2e_scope_all_files_forward_switches_tab() {
    let mut h = harness();
    find_setup(&mut h, "zz", "target");
    second_tab(&mut h, "target here");
    h.state_mut().activate(0);
    h.state_mut().settings.search_scope = SearchScope::AllOpenFiles;
    assert!(h.state_mut().find_next(false));
    assert_eq!(h.state().active, 1);
    assert_eq!(h.state().doc().editor.selected_text(), "target");
}

/// All-open-files scope backward switches to an earlier tab.
#[test]
fn test_find_e2e_scope_all_files_backward_switches_tab() {
    let mut h = harness();
    find_setup(&mut h, "target", "target");
    second_tab(&mut h, "zz");
    h.state_mut().activate(1);
    h.state_mut().settings.search_scope = SearchScope::AllOpenFiles;
    assert!(h.state_mut().find_next(true));
    assert_eq!(h.state().active, 0);
    assert_eq!(h.state().doc().editor.selected_text(), "target");
}

/// All-open-files scope searches read-only tabs too (only non-Text tabs are skipped).
#[test]
fn test_find_e2e_scope_all_files_searches_read_only_tabs() {
    let mut h = harness();
    find_setup(&mut h, "zz", "target");
    second_tab(&mut h, "target");
    h.state_mut().tabs[1].doc.read_only = true;
    h.state_mut().activate(0);
    h.state_mut().settings.search_scope = SearchScope::AllOpenFiles;
    assert!(
        h.state_mut().find_next(false),
        "read-only tab is still searched"
    );
    assert_eq!(h.state().active, 1);
    assert_eq!(h.state().doc().editor.selected_text(), "target");
}

/// With wrap on, all-open-files comes back to the current file and stays there.
#[test]
fn test_find_e2e_scope_all_files_wraps_back_to_current_file() {
    let mut h = harness();
    find_setup(&mut h, "target", "target");
    second_tab(&mut h, "nothing here");
    h.state_mut().activate(0);
    // Park the caret after the only match of the current file.
    h.state_mut()
        .doc_mut()
        .editor
        .select_range(TextPosition::new(0, 6), TextPosition::new(0, 6));
    h.state_mut().settings.search_scope = SearchScope::AllOpenFiles;
    assert!(h.state_mut().find_next(false));
    assert_eq!(h.state().active, 0, "wrapped back to the current file");
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 0)
    );
}

/// Replace All in selection scope touches only the selection; with no selection
/// it replaces nothing and reports why.
#[test]
fn test_find_e2e_scope_selection_replace_all_only_touches_selection() {
    let mut h = harness();
    find_setup(&mut h, "aa aa\naa aa", "aa");
    h.state_mut().find.replacement = "X".into();
    h.state_mut().settings.search_scope = SearchScope::Selection;
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 5));
    h.state_mut().replace_all();
    assert_eq!(text(&mut h), "X X\naa aa");
    // Without a selection nothing is replaced and the reason is reported.
    find_setup(&mut h, "aa aa", "aa");
    h.state_mut().find.replacement = "X".into();
    h.state_mut().settings.search_scope = SearchScope::Selection;
    h.state_mut().replace_all();
    assert_eq!(text(&mut h), "aa aa", "no selection: nothing replaced");
    assert!(h.state().find.info.is_some());
}

/// Replace All over all open files updates every tab and reports the total (4).
#[test]
fn test_find_e2e_scope_all_files_replace_all_reports_total() {
    let mut h = harness();
    find_setup(&mut h, "aa bb aa", "aa");
    second_tab(&mut h, "aa bb aa");
    h.state_mut().find.replacement = "X".into();
    h.state_mut().settings.search_scope = SearchScope::AllOpenFiles;
    h.state_mut().replace_all();
    assert_eq!(h.state().tabs[0].doc.editor.lines.join("\n"), "X bb X");
    assert_eq!(h.state().tabs[1].doc.editor.lines.join("\n"), "X bb X");
    let info = h.state().find.info.clone().unwrap_or_default();
    assert!(info.contains("4"), "info mentions the total: {info:?}");
    let status = h.state().status.clone();
    assert!(
        status.is_some_and(|(s, _)| s.contains("4")),
        "status mentions the total"
    );
}

// ── Group C: regex dialect baseline ──────────────────────────────────────────

/// Unix: `\d+` finds "123" then "45"; `(a)(b)` -> `\2\1` turns "ab" into "ba".
#[test]
fn test_find_e2e_regex_unix_classes_and_group_references() {
    let mut h = harness();
    find_setup(&mut h, "ab 123 cd 45", r"\d+");
    set_regex(&mut h, RegexFlavor::Unix);
    assert!(h.state_mut().find_next(false));
    assert_eq!(h.state().doc().editor.selected_text(), "123");
    assert!(h.state_mut().find_next(false));
    assert_eq!(h.state().doc().editor.selected_text(), "45");
    find_setup(&mut h, "ab", "(a)(b)");
    set_regex(&mut h, RegexFlavor::Unix);
    h.state_mut().find.replacement = r"\2\1".into();
    h.state_mut().replace_all();
    assert_eq!(text(&mut h), "ba");
}

/// Perl lookaround: `a(?=b)` matches only the first "a"; `(?<=a)b` only the "b"
/// after "a"; `a(?!b)` only the second "a".
#[test]
fn test_find_e2e_regex_perl_lookaround() {
    let mut h = harness();
    find_setup(&mut h, "ab ac", "a(?=b)");
    set_regex(&mut h, RegexFlavor::Perl);
    h.run_steps(2);
    assert_eq!(h.state().find.live.total, 1);
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 0)
    );
    assert_eq!(h.state().doc().editor.selected_text(), "a");
    find_setup(&mut h, "ab ac", "(?<=a)b");
    set_regex(&mut h, RegexFlavor::Perl);
    h.run_steps(2);
    assert_eq!(h.state().find.live.total, 1);
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 1)
    );
    assert_eq!(h.state().doc().editor.selected_text(), "b");
    find_setup(&mut h, "ab ac", "a(?!b)");
    set_regex(&mut h, RegexFlavor::Perl);
    h.run_steps(2);
    assert_eq!(h.state().find.live.total, 1);
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 3)
    );
}

/// Perl lazy quantifier stops at the first "b"; greedy runs to the last.
#[test]
fn test_find_e2e_regex_perl_lazy_quantifier() {
    let mut h = harness();
    find_setup(&mut h, "axxb ayyb", "a.+?b");
    set_regex(&mut h, RegexFlavor::Perl);
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.end(),
        TextPosition::new(0, 4),
        "lazy: axxb only"
    );
    find_setup(&mut h, "axxb ayyb", "a.+b");
    set_regex(&mut h, RegexFlavor::Perl);
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.end(),
        TextPosition::new(0, 9),
        "greedy: the whole line"
    );
}

/// Perl `$2$1` and `$2x$1` references: the digit run ends at the first letter.
#[test]
fn test_find_e2e_regex_perl_dollar_references() {
    let mut h = harness();
    find_setup(&mut h, "ab", "(a)(b)");
    set_regex(&mut h, RegexFlavor::Perl);
    h.state_mut().find.replacement = "$2$1".into();
    h.state_mut().replace_all();
    assert_eq!(text(&mut h), "ba");
    find_setup(&mut h, "ab", "(a)(b)");
    set_regex(&mut h, RegexFlavor::Perl);
    h.state_mut().find.replacement = "$2x$1".into();
    h.state_mut().replace_all();
    assert_eq!(text(&mut h), "bxa", "the reference is not swallowed by 'x'");
}

/// UltraEdit anchors: `%ab` only at a line start, `ab$` only at a line end,
/// `^$picked` matches a literal "$picked".
#[test]
fn test_find_e2e_regex_ultraedit_anchors_and_escapes() {
    let mut h = harness();
    find_setup(&mut h, "ab one\nend ab", "%ab");
    set_regex(&mut h, RegexFlavor::UltraEdit);
    h.run_steps(2);
    assert_eq!(h.state().find.live.total, 1, "only the line-start ab");
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 0)
    );
    find_setup(&mut h, "ab one\nend ab", "ab$");
    set_regex(&mut h, RegexFlavor::UltraEdit);
    h.run_steps(2);
    assert_eq!(h.state().find.live.total, 1, "only the line-end ab");
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(1, 4)
    );
    find_setup(&mut h, "$picked ok", "^$picked");
    set_regex(&mut h, RegexFlavor::UltraEdit);
    h.state_mut().find.replacement = "P".into();
    h.state_mut().replace_all();
    assert_eq!(text(&mut h), "P ok", "^$ escapes the literal dollar");
}

/// UltraEdit quantifiers and alternation: `te++st` matches "tst" and "test";
/// `^{John^}^{Tom^}` matches both names.
#[test]
fn test_find_e2e_regex_ultraedit_quantifiers_and_alternation() {
    let mut h = harness();
    find_setup(&mut h, "tst test", "te++st");
    set_regex(&mut h, RegexFlavor::UltraEdit);
    assert!(h.state_mut().find_next(false));
    assert_eq!(h.state().doc().editor.selected_text(), "tst");
    assert!(h.state_mut().find_next(false));
    assert_eq!(h.state().doc().editor.selected_text(), "test");
    find_setup(&mut h, "John and Tom", "^{John^}^{Tom^}");
    set_regex(&mut h, RegexFlavor::UltraEdit);
    h.run_steps(2);
    assert_eq!(h.state().find.live.total, 2);
    assert!(h.state_mut().find_next(false));
    assert_eq!(h.state().doc().editor.selected_text(), "John");
}

/// UltraEdit tagged groups `^(...^)`, replacement `^2 ^1`, plus `^t` (tab) and
/// `^p` (CR/LF) in the replacement.
#[test]
fn test_find_e2e_regex_ultraedit_tagged_groups_and_codes() {
    let mut h = harness();
    find_setup(&mut h, "hello folks", "^(h*o^) ^(f*s^)");
    set_regex(&mut h, RegexFlavor::UltraEdit);
    h.state_mut().find.replacement = "^2 ^1".into();
    h.state_mut().replace_all();
    assert_eq!(text(&mut h), "folks hello");
    find_setup(&mut h, "x mid y", "mid");
    set_regex(&mut h, RegexFlavor::UltraEdit);
    h.state_mut().find.replacement = "m^tn".into();
    h.state_mut().replace_all();
    assert_eq!(text(&mut h), "x m\tn y", "^t inserts a real tab");
    find_setup(&mut h, "x mid y", "mid");
    set_regex(&mut h, RegexFlavor::UltraEdit);
    h.state_mut().find.replacement = "m^pn".into();
    h.state_mut().replace_all();
    assert_eq!(text(&mut h), "x m\nn y", "^p breaks the line");
}

/// Unix and Perl replacement escapes `\t` `\n` `\r\n` `\f` produce real controls.
#[test]
fn test_find_e2e_regex_replacement_escape_codes_per_dialect() {
    let mut h = harness();
    for flavor in [RegexFlavor::Unix, RegexFlavor::Perl] {
        for (rep, want) in [
            (r"\t", "a\tb"),
            (r"\n", "a\nb"),
            (r"\r\n", "a\nb"),
            (r"\f", "a\u{000c}b"),
        ] {
            find_setup(&mut h, "a,b", ",");
            set_regex(&mut h, flavor);
            h.state_mut().find.replacement = rep.into();
            h.state_mut().replace_all();
            assert_eq!(text(&mut h), want, "{flavor:?} replacement {rep:?}");
        }
    }
}

/// An invalid pattern fails without panicking in every dialect, with a message.
#[test]
fn test_find_e2e_regex_invalid_pattern_errors_in_every_dialect() {
    let mut h = harness();
    for (flavor, pattern) in [
        (RegexFlavor::Unix, "("),
        (RegexFlavor::Perl, "(?<=a"),
        (RegexFlavor::UltraEdit, "%("),
    ] {
        find_setup(&mut h, "ab", pattern);
        set_regex(&mut h, flavor);
        assert!(
            !h.state_mut().find_next(false),
            "{flavor:?} must reject {pattern:?}"
        );
        assert!(
            h.state().find.info.is_some(),
            "{flavor:?} must report the error for {pattern:?}"
        );
    }
}

/// With regex off the replacement is literal: `$1^1\t` is inserted verbatim.
#[test]
fn test_find_e2e_regex_off_makes_replacement_literal() {
    let mut h = harness();
    find_setup(&mut h, "k", "k");
    h.state_mut().find.replacement = "$1^1\\t".into();
    h.state_mut().replace_all();
    assert_eq!(text(&mut h), "$1^1\\t", "no expansion without regex");
}

/// Cross-line patterns and bookmarks: Unix `k1\nv1` -> "K V" shifts bookmarks up;
/// UltraEdit `^(k2^)^p^(v2^)` -> `^2:^1` joins lines; `\p{L}+` stays per line.
#[test]
fn test_find_e2e_regex_cross_line_with_bookmarks() {
    let mut h = harness();
    find_setup(&mut h, "a k1\nv1 b\nend", "k1\\nv1");
    set_regex(&mut h, RegexFlavor::Unix);
    h.state_mut().doc_mut().editor.bookmarks.insert(2);
    h.state_mut().find.replacement = "K V".into();
    h.state_mut().replace_all();
    assert_eq!(text(&mut h), "a K V b\nend");
    assert_eq!(
        h.state()
            .doc()
            .editor
            .bookmarks
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        vec![1],
        "the bookmark shifts up by the net line count"
    );
    find_setup(&mut h, "k2\nv2\nend", "^(k2^)^p^(v2^)");
    set_regex(&mut h, RegexFlavor::UltraEdit);
    h.state_mut().find.replacement = "^2:^1".into();
    h.state_mut().replace_all();
    assert_eq!(text(&mut h), "v2:k2\nend");
    // `\p{L}+` is the regex crate's Unicode property syntax: stays line-oriented.
    find_setup(&mut h, "ab\ncd", r"\p{L}+");
    set_regex(&mut h, RegexFlavor::Unix);
    h.run_steps(2);
    assert_eq!(h.state().find.live.total, 2, "one match per line");
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 0)
    );
}

// ── Group D: filter lines ────────────────────────────────────────────────────

/// Show mode folds the non-matching lines (1 and 3); line 0 and the caret's
/// line stay visible.
#[test]
fn test_find_e2e_filter_show_hides_non_matching_lines() {
    let mut h = harness();
    find_setup(&mut h, "keep\nskip\nkeep\nskip", "keep");
    h.state_mut().settings.find_filter_lines = true;
    h.state_mut().settings.find_filter_show = true;
    h.run_steps(3);
    let folds = h.state().tabs[0].view.folds.active();
    assert_eq!(folds.len(), 2);
    assert_eq!((folds[0].header, folds[0].end), (0, 1));
    assert_eq!((folds[1].header, folds[1].end), (2, 3));
    assert_eq!(h.state().tabs[0].view.fold_header_for_line(1), Some(0));
    assert_eq!(h.state().tabs[0].view.fold_header_for_line(3), Some(2));
    assert_eq!(h.state().tabs[0].view.fold_header_for_line(0), None);
}

/// Hide mode folds the matching lines instead.
#[test]
fn test_find_e2e_filter_hide_mode_hides_matching_lines() {
    let mut h = harness();
    find_setup(&mut h, "keep\nskip\nkeep\nskip", "skip");
    h.state_mut().settings.find_filter_lines = true;
    h.state_mut().settings.find_filter_show = false;
    h.run_steps(3);
    let folds = h.state().tabs[0].view.folds.active();
    assert_eq!(folds.len(), 2);
    assert_eq!((folds[0].header, folds[0].end), (0, 1));
    assert_eq!((folds[1].header, folds[1].end), (2, 3));
    assert_eq!(h.state().tabs[0].view.fold_header_for_line(1), Some(0));
}

/// The caret's line is exempt from hiding, and the exemption follows the caret.
#[test]
fn test_find_e2e_filter_caret_line_is_exempt_and_follows_the_caret() {
    let mut h = harness();
    find_setup(&mut h, "keep\nskip\nkeep\nskip", "keep");
    h.state_mut().settings.find_filter_lines = true;
    h.state_mut().settings.find_filter_show = true;
    // Park the caret on line 1: it would be hidden, so it is exempt instead.
    h.state_mut()
        .doc_mut()
        .editor
        .select_range(TextPosition::new(1, 0), TextPosition::new(1, 0));
    h.run_steps(3);
    let folds = h.state().tabs[0].view.folds.active();
    assert_eq!(folds.len(), 1);
    assert_eq!(
        (folds[0].header, folds[0].end),
        (2, 3),
        "only line 3 hidden"
    );
    // Move the caret to line 3: line 1 is hidden again, line 3 becomes exempt.
    h.state_mut()
        .doc_mut()
        .editor
        .select_range(TextPosition::new(3, 0), TextPosition::new(3, 0));
    h.run_steps(3);
    let folds = h.state().tabs[0].view.folds.active();
    assert_eq!(folds.len(), 1);
    assert_eq!(
        (folds[0].header, folds[0].end),
        (0, 1),
        "only line 1 hidden"
    );
    assert_eq!(h.state().tabs[0].view.fold_header_for_line(3), None);
}

/// Changing the query recomputes the hidden set.
#[test]
fn test_find_e2e_filter_recomputes_when_query_changes() {
    let mut h = harness();
    find_setup(&mut h, "aa\nbb\naa\ncc", "aa");
    h.state_mut().settings.find_filter_lines = true;
    h.run_steps(3);
    let folds = h.state().tabs[0].view.folds.active();
    assert_eq!(folds.len(), 2, "aa: lines 1 and 3 hidden");
    assert_eq!((folds[0].header, folds[0].end), (0, 1));
    assert_eq!((folds[1].header, folds[1].end), (2, 3));
    h.state_mut().find.query = "cc".into();
    h.run_steps(3);
    let folds = h.state().tabs[0].view.folds.active();
    assert_eq!(folds.len(), 1, "cc: only lines 1..=2 hidden");
    assert_eq!((folds[0].header, folds[0].end), (0, 2));
}

/// Turning the filter off restores the pre-filter fold state (here: no folds).
#[test]
fn test_find_e2e_filter_off_restores_previous_folds() {
    let mut h = harness();
    find_setup(&mut h, "keep\nskip\nkeep\nskip", "keep");
    h.state_mut().settings.find_filter_lines = true;
    h.run_steps(3);
    assert!(!h.state().tabs[0].view.folds.active().is_empty());
    h.state_mut().settings.find_filter_lines = false;
    h.run_steps(3);
    assert!(h.state().tabs[0].view.folds.active().is_empty());
    assert!(!h.state().tabs[0].view.has_folds());
}

/// An edit above the hidden run shifts the fold ranges instead of corrupting them.
#[test]
fn test_find_e2e_filter_survives_an_edit_above_the_hidden_run() {
    let mut h = harness();
    find_setup(&mut h, "keep\nskip\nkeep\nskip", "keep");
    h.state_mut().settings.find_filter_lines = true;
    h.run_steps(3);
    assert_eq!(h.state().tabs[0].view.folds.active().len(), 2);
    // The same document edit route replace_tab uses: set_text + version bump.
    let s = h.state_mut();
    s.doc_mut().editor.set_text("new\nkeep\nskip\nkeep\nskip");
    s.doc_mut().version += 1;
    h.run_steps(3);
    let folds = h.state().tabs[0].view.folds.active();
    assert_eq!(folds.len(), 2);
    assert_eq!(
        (folds[0].header, folds[0].end),
        (1, 2),
        "shifted by one line"
    );
    assert_eq!(
        (folds[1].header, folds[1].end),
        (3, 4),
        "shifted by one line"
    );
}

/// Closing the find window restores the folds the filter had taken over.
#[test]
fn test_find_e2e_filter_closing_the_window_restores_folds() {
    let mut h = harness();
    find_setup(&mut h, "keep\nskip\nkeep\nskip", "keep");
    h.state_mut().settings.find_filter_lines = true;
    h.run_steps(3);
    assert!(!h.state().tabs[0].view.folds.active().is_empty());
    h.state_mut().find.visible = false;
    h.run_steps(2);
    assert!(h.state().tabs[0].view.folds.active().is_empty());
    assert!(!h.state().tabs[0].view.has_folds());
}

/// With code folding ON, turning it OFF through the command clears every tab's
/// folds but must not silently drop an applied line filter: the find bar
/// re-applies the filter on the next frame.
#[test]
fn test_find_e2e_filter_survives_turning_code_folding_off() {
    let mut h = harness();
    find_setup(&mut h, "keep\nskip\nkeep", "keep");
    // The harness default is code_folding = false; turn it ON first so the
    // command below flips it OFF and actually reaches the clear_folds() block
    // in actions.rs (the direct-settings route does not).
    h.state_mut().settings.code_folding = true;
    h.state_mut().settings.find_filter_lines = true;
    h.state_mut().settings.find_filter_show = true;
    h.run_steps(3);
    assert_eq!(h.state().tabs[0].view.folds.active().len(), 1);
    // The command route is what reaches the clear_folds() block in actions.rs.
    h.state_mut().pending.push(C::ToggleCodeFolding);
    h.run_steps(3);
    assert!(
        !h.state().settings.code_folding,
        "the toggle went ON -> OFF"
    );
    let folds = h.state().tabs[0].view.folds.active();
    assert_eq!(folds.len(), 1, "the filter was re-applied, not dropped");
    assert_eq!((folds[0].header, folds[0].end), (0, 1));
}

// ── Group B2: selection-scope regressions (scope memory) ─────────────────────

/// Replace All in selection scope resizes the remembered block to the
/// replacement result: the next Find Next stays inside the new block (or
/// reports not found when nothing is left inside it).
#[test]
fn test_find_e2e_scope_selection_replace_all_then_next_stays_inside_the_block() {
    let mut h = harness();
    find_setup(&mut h, "ab ab\nab ab", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 5));
    h.state_mut().find.replacement = "X".into();
    h.state_mut().replace_all();
    assert_eq!(text(&mut h), "X X\nab ab");
    // The scope is the resized block (line 0 only), still remembered right
    // after the replacement.
    assert_eq!(
        h.state().find.selection_scope.map(|(_, _, s, e)| (s, e)),
        Some((TextPosition::new(0, 0), TextPosition::new(0, 3))),
        "Replace All rewrote the block: the scope follows it"
    );
    // No match left inside the block ("X X" has no "ab"): the next frames drop
    // the scope and the following Find Next reports NOT FOUND.
    h.run_steps(3);
    assert!(
        h.state().find.selection_scope.is_none(),
        "no match remains inside: the scope is dropped"
    );
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
    assert_eq!(h.state().find.live.scope_total, None);
    // No range any more (and no user selection since): the next press is NOT
    // FOUND — no whole-file fallback, nothing is selected.
    let before = h.state().doc().editor.selection.clone();
    assert!(
        !h.state_mut().find_next(false),
        "no range: not found, no whole-file fallback"
    );
    assert_eq!(h.state().doc().editor.selection, before);
    assert!(h.state().find.selection_scope.is_none());
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
    h.state_mut().confirm = None;
}

/// Repeated replaces inside the "Selected text" block keep the yellow range
/// alive and resize it with each replacement; the count follows the remaining
/// unreplaced matches.
#[test]
fn test_find_e2e_scope_selection_survives_three_replaces_inside_the_block() {
    let mut h = harness();
    find_setup(&mut h, "ab ab\nab ab\nab", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    h.state_mut().settings.search_wrap_around = false;
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(1, 5));
    h.state_mut().find.replacement = "X".into();
    assert!(h.state_mut().find_next(false), "first match inside");
    h.run_steps(2);
    assert_eq!(h.state().find.live.scope_total, Some(4));
    let expectations = [
        ("X ab\nab ab\nab", (1, 5), 3),
        ("X X\nab ab\nab", (1, 5), 2),
        ("X X\nX ab\nab", (1, 4), 1),
    ];
    for (want_text, end, total) in expectations {
        h.state_mut().replace_once();
        h.run_steps(2);
        assert_eq!(text(&mut h), want_text);
        let (s, e) = h
            .state()
            .find
            .selection_scope
            .map(|(_, _, s, e)| (s, e))
            .expect("the scope survives the replace");
        assert_eq!(
            (s, e),
            (TextPosition::new(0, 0), TextPosition::new(end.0, end.1))
        );
        assert_eq!(
            h.state().tabs[h.state().active].view.find_scope,
            Some((TextPosition::new(0, 0), TextPosition::new(end.0, end.1))),
            "the view paints the resized yellow range"
        );
        assert_eq!(h.state().find.live.scope_total, Some(total));
    }
    // Wrap off, nothing left inside the block: no further match — and that
    // not-found press has run through the whole range, so the scope ends.
    assert!(!h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(1, 2),
        "the selection stays on the last replaced match, line 1"
    );
    assert!(h.state().find.selection_scope.is_none());
    h.run_steps(2);
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
}

/// A longer replacement grows the remembered scope so later matches inside the
/// grown range are still found.
#[test]
fn test_find_e2e_scope_selection_survives_replaces_with_longer_replacement() {
    let mut h = harness();
    find_setup(&mut h, "ab ab ab\nend", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    h.state_mut().settings.search_wrap_around = false;
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 8));
    h.state_mut().find.replacement = "XYZW".into();
    assert!(h.state_mut().find_next(false), "first match inside");
    // Replaces 1 and 2: matches remain inside, the scope survives and grows.
    for end in [10u32, 12] {
        h.state_mut().replace_once();
        // The replace re-arms the scope synchronously; later frames keep it
        // alive while matches remain inside.
        let (_, e) = h
            .state()
            .find
            .selection_scope
            .map(|(_, _, s, e)| (s, e))
            .expect("the scope survives the replace");
        assert_eq!(e, TextPosition::new(0, end as usize));
        h.run_steps(2);
    }
    // The third Find Next landed on (0,10)-(0,12): the last match inside.
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 10)
    );
    assert_eq!(
        h.state().doc().editor.selection.end(),
        TextPosition::new(0, 12)
    );
    // The third replace leaves no match inside: the Find Next that follows it
    // (inside `replace_once`) reports not found and ENDS the scope.
    h.state_mut().replace_once();
    h.run_steps(2);
    assert!(
        h.state().find.selection_scope.is_none(),
        "no match remains: the not-found search ends the scope"
    );
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 14),
        "the caret stays at the end of the last replacement"
    );
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
    assert_eq!(text(&mut h), "XYZW XYZW XYZW\nend");
}

/// A replacement containing a newline shifts the remembered scope down: the end
/// moves by whole lines, and matches below the replacement stay inside.
#[test]
fn test_find_e2e_scope_selection_survives_replaces_with_newline_in_replacement() {
    // A: single-line scope, replacement spans two lines.
    let mut h = harness();
    find_setup(&mut h, "ab cd ab\nzz", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    h.state_mut().settings.search_wrap_around = false;
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 8));
    h.state_mut().find.replacement = "x\ny".into();
    assert!(h.state_mut().find_next(false));
    h.state_mut().replace_once();
    h.run_steps(2);
    assert_eq!(text(&mut h), "x\ny cd ab\nzz");
    let (_, e) = h
        .state()
        .find
        .selection_scope
        .map(|(_, _, s, e)| (s, e))
        .expect("the scope survives the replace");
    assert_eq!(e, TextPosition::new(1, 7), "the end dropped one line");
    // The Find Next that followed the replace landed below the inserted
    // newline, inside the shifted scope.
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(1, 5)
    );
    assert_eq!(
        h.state().doc().editor.selection.end(),
        TextPosition::new(1, 7)
    );

    // B: multi-line scope, the tail moves down whole lines.
    find_setup(&mut h, "ab\nzz\nend", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(2, 3));
    h.state_mut().find.replacement = "x\ny".into();
    assert!(h.state_mut().find_next(false));
    h.state_mut().replace_once();
    assert_eq!(text(&mut h), "x\ny\nzz\nend");
    // The replace re-arms the shifted scope synchronously; the new block no
    // longer contains the query, so the Find Next that follows the replace
    // finds nothing inside and ENDS the scope right away.
    assert!(
        h.state().find.selection_scope.is_none(),
        "the not-found search after the replace ends the scope"
    );
    h.run_steps(2);
    assert!(h.state().find.selection_scope.is_none());
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
}

/// Replace All resizes the remembered block to the replacement result.
#[test]
fn test_find_e2e_scope_selection_replace_all_keeps_the_resized_block() {
    let mut h = harness();
    find_setup(&mut h, "ab ab\nab ab", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 5));
    h.state_mut().find.replacement = "X".into();
    h.state_mut().replace_all();
    assert_eq!(text(&mut h), "X X\nab ab");
    assert_eq!(
        h.state().find.selection_scope.map(|(_, _, s, e)| (s, e)),
        Some((TextPosition::new(0, 0), TextPosition::new(0, 3))),
        "the scope is the resized block"
    );
}

/// Replace All with a replacement that still contains matches: the scope stays
/// alive across frames and Find Next walks the remaining matches inside it.
#[test]
fn test_find_e2e_scope_selection_replace_all_grown_block_stays_alive() {
    let mut h = harness();
    find_setup(&mut h, "ab ab\nzz", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 5));
    h.state_mut().find.replacement = "ab!".into();
    h.state_mut().replace_all();
    h.run_steps(3);
    assert_eq!(text(&mut h), "ab! ab!\nzz");
    assert_eq!(
        h.state().find.selection_scope.map(|(_, _, s, e)| (s, e)),
        Some((TextPosition::new(0, 0), TextPosition::new(0, 7)))
    );
    assert_eq!(
        h.state().tabs[h.state().active].view.find_scope,
        Some((TextPosition::new(0, 0), TextPosition::new(0, 7)))
    );
    assert_eq!(h.state().find.live.scope_total, Some(2));
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 0)
    );
    assert_eq!(
        h.state().doc().editor.selection.end(),
        TextPosition::new(0, 2)
    );
}

/// When no match remains inside the range the yellow scope disappears and the
/// next search reports NOT FOUND (no whole-file fallback).
#[test]
fn test_find_e2e_scope_selection_yellow_disappears_when_no_match_remains() {
    // Replace All: the live selection is the new block, the scope is dropped.
    let mut h = harness();
    find_setup(&mut h, "ab ab\nab", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 5));
    h.state_mut().find.replacement = "X".into();
    h.state_mut().replace_all();
    h.run_steps(3);
    assert!(
        h.state().find.selection_scope.is_none(),
        "zero matches inside: the scope is dropped"
    );
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
    assert_eq!(h.state().find.live.scope_total, None);
    // Not found: with no range left the search never falls back to the file.
    let before = h.state().doc().editor.selection.clone();
    assert!(!h.state_mut().find_next(false), "not found, no fallback");
    assert_eq!(h.state().doc().editor.selection, before);
    assert!(h.state().find.selection_scope.is_none());
    h.state_mut().confirm = None;

    // Replace twice: the Find Next between the two presses WRAPS inside the
    // scope (back to the second match) and ends it; the Find Next after the
    // second replace then runs in whole-file mode and wraps to line 1.
    find_setup(&mut h, "ab ab\nab", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 5));
    h.state_mut().find.replacement = "X".into();
    assert!(h.state_mut().find_next(false));
    h.state_mut().replace_once();
    h.run_steps(2);
    assert!(h.state().find.selection_scope.is_some());
    // This press wraps inside the scope: it ends the highlighted range.
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 2),
        "the wrap press lands back on the scope's remaining match"
    );
    assert!(h.state().find.selection_scope.is_none());
    // This Replace has no range left (the wrap press ended the scope): not
    // found — the text and the selection are untouched, no whole-file search.
    h.state_mut().replace_once();
    h.run_steps(3);
    assert_eq!(text(&mut h), "X ab\nab", "nothing replaced without a range");
    assert!(h.state().find.selection_scope.is_none());
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
    assert_eq!(h.state().find.live.scope_total, None);
    assert_eq!(
        (
            h.state().doc().editor.selection.start(),
            h.state().doc().editor.selection.end()
        ),
        (TextPosition::new(0, 2), TextPosition::new(0, 4)),
        "the selection stays where the wrap press left it"
    );
    assert!(
        matches!(h.state().confirm, Some(Confirm::Message { .. })),
        "the replace reports not found in a message box"
    );
    h.state_mut().confirm = None;
    assert!(h.state().find.selection_scope.is_none());
}

/// Undoing a replace inside the scope drops the remembered range: the stale
/// bounds are never applied. The undo-restored selection is programmatic (no
/// user-selection flag), so it never arms a scope: the next Find Next reports
/// NOT FOUND instead of searching, and nothing changes.
#[test]
fn test_find_e2e_scope_undo_invalidates_the_remembered_bounds() {
    let mut h = harness();
    find_setup(&mut h, "ab ab\nab ab", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    h.state_mut().settings.search_wrap_around = false;
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 5));
    h.state_mut().find.replacement = "X".into();
    assert!(h.state_mut().find_next(false));
    h.state_mut().replace_once();
    h.run_steps(2);
    assert!(h.state().find.selection_scope.is_some());
    // Undo the replacement through the real command route: the document
    // version bumps and the pre-edit selection is restored programmatically.
    h.state_mut().pending.push(C::Undo);
    h.run_steps(2);
    // The undo bumps the document version, so the remembered range is stale:
    // it paints nothing, and the next search drops it instead of applying it.
    assert!(
        h.state().tabs[h.state().active].view.find_scope.is_none(),
        "undo invalidates the remembered range (the stale yellow goes away)"
    );
    // The next search reports not found: the restored programmatic selection
    // cannot arm a scope, and there is no whole-file fallback.
    let before = h.state().doc().editor.selection.clone();
    assert!(
        !h.state_mut().find_next(false),
        "no range after the undo: not found, no fallback"
    );
    assert_eq!(h.state().doc().editor.selection, before);
    assert!(h.state().find.selection_scope.is_none());
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
    h.state_mut().confirm = None;
}

/// Redo after an undo also restores a programmatic selection: the scope stays
/// dropped. Replace All is used so the redo restores the NEW BLOCK — a
/// non-empty selection that a caret-only scenario would never discriminate.
#[test]
fn test_find_e2e_scope_redo_after_undo_does_not_rearm_the_scope() {
    let mut h = harness();
    find_setup(&mut h, "ab ab\nzz", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 5));
    h.state_mut().find.replacement = "X".into();
    h.state_mut().replace_all();
    h.run_steps(2);
    assert_eq!(text(&mut h), "X X\nzz");
    // Nothing is left inside the block: the scope was dropped, and the
    // replaced block left behind is programmatic (no user flag), so nothing
    // re-arms the scope in the following frames.
    assert!(h.state().find.selection_scope.is_none());
    h.state_mut().pending.push(C::Undo);
    h.run_steps(2);
    assert!(
        h.state().find.selection_scope.is_none(),
        "undo invalidates the remembered range"
    );
    // Redo re-applies the replacement and restores the new block (0,0)-(0,3)
    // as a live selection: it is programmatic, so the scope never re-arms.
    h.state_mut().pending.push(C::Redo);
    // One frame: the restored block carries no user-selection flag, so it
    // cannot re-arm the scope here (in a pre-flag design the restored block
    // would re-arm for one frame until the zero-match drop cleaned it up), so
    // asserting after this frame is what makes the test discriminate.
    h.run_steps(1);
    assert!(
        h.state().find.selection_scope.is_none(),
        "redo must not re-arm the scope from the restored block"
    );
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
    h.run_steps(2);
    assert_eq!(text(&mut h), "X X\nzz");
    assert!(
        h.state().find.selection_scope.is_none(),
        "redo must not re-arm the scope from the restored block"
    );
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
}

/// A selection made while the find window was closed is armed by the FIRST
/// Find Next: selecting alone shows no yellow (the block is just the live
/// selection), and the search turns it into the scope.
#[test]
fn test_find_e2e_scope_first_find_next_arms_the_scope_from_the_selection() {
    let mut h = harness();
    {
        let s = h.state_mut();
        s.settings.search_match_case = false;
        s.settings.search_whole_word = false;
        s.settings.search_regex = false;
        s.settings.search_scope = SearchScope::Selection;
        s.settings.search_wrap_around = true;
        s.doc_mut().editor.set_text("ab ab\nzz");
        s.doc_mut().version += 1;
        s.doc_mut()
            .editor
            .select_range(TextPosition::new(0, 0), TextPosition::new(0, 5));
        s.tab_mut().view.user_selected = true;
        s.find.query = "ab".into();
        s.find.visible = false;
    }
    h.run_steps(3);
    // Open the find/replace window through the real command route. Opening
    // with a selection pre-fills the query from it (existing behaviour), so
    // the query is set afterwards, as a user would type it.
    h.state_mut().pending.push(C::Replace);
    h.run_steps(3);
    h.state_mut().find.query = "ab".into();
    h.run_steps(2);
    // Selecting alone never arms the scope: the block is just the live selection.
    assert!(
        h.state().tabs[h.state().active].view.find_scope.is_none(),
        "no yellow before the first search"
    );
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 0)
    );
    assert_eq!(
        h.state().doc().editor.selection.end(),
        TextPosition::new(0, 2)
    );
    assert_eq!(
        h.state().tabs[h.state().active].view.find_scope,
        Some((TextPosition::new(0, 0), TextPosition::new(0, 5))),
        "the first Find Next arms the scope from the selection"
    );
}

/// A selection made in another scope mode is armed by the FIRST Find Next
/// after the user switches to "Selected text"; selecting alone shows no yellow.
#[test]
fn test_find_e2e_scope_first_find_next_arms_after_switching_to_selected_text_scope() {
    let mut h = harness();
    find_setup(&mut h, "ab ab\nzz", "ab");
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 5));
    h.run_steps(3);
    h.state_mut().settings.search_scope = SearchScope::Selection;
    h.run_steps(3);
    assert!(
        h.state().tabs[h.state().active].view.find_scope.is_none(),
        "selecting alone never arms the scope"
    );
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 0)
    );
    assert_eq!(
        h.state().tabs[h.state().active].view.find_scope,
        Some((TextPosition::new(0, 0), TextPosition::new(0, 5))),
        "the first Find Next arms the scope from the selection"
    );
}

/// A selection that already exists on a tab is armed by the FIRST Find Next
/// after the user switches back to that tab.
#[test]
fn test_find_e2e_scope_first_find_next_arms_for_the_selection_of_a_tab_switched_to() {
    let mut h = harness();
    find_setup(&mut h, "zz", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    second_tab(&mut h, "ab ab\nzz");
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 5));
    h.state_mut().activate(0);
    h.run_steps(2);
    h.state_mut().activate(1);
    h.run_steps(3);
    assert!(
        h.state().tabs[1].view.find_scope.is_none(),
        "selecting alone never arms the scope"
    );
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 0),
        "the first match inside the tab's selection"
    );
    assert_eq!(
        h.state().tabs[1].view.find_scope,
        Some((TextPosition::new(0, 0), TextPosition::new(0, 5))),
        "the first Find Next arms the scope from the tab's selection"
    );
}

/// An empty or invalid query never drops the armed scope: the range must
/// survive while the user is still typing, and the search works once the
/// query becomes valid. (Selecting alone arms nothing: the block becomes the
/// scope only when the first valid search runs.)
#[test]
fn test_find_e2e_scope_survives_an_empty_query_until_the_user_types() {
    let mut h = harness();
    find_setup(&mut h, "ab ab\nzz", "");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 5));
    h.run_steps(5);
    assert_eq!(
        h.state().find.selection_scope.map(|(_, _, s, e)| (s, e)),
        None,
        "selecting alone never arms the scope"
    );
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
    // An invalid regex is the same: still nothing armed while typing.
    h.state_mut().find.query = "(".into();
    h.state_mut().settings.search_regex = true;
    h.run_steps(3);
    assert!(h.state().find.selection_scope.is_none());
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
    // Once the query is valid the FIRST search arms the block as the scope.
    h.state_mut().find.query = "ab".into();
    h.state_mut().settings.search_regex = false;
    h.run_steps(3);
    assert!(
        h.state().find.selection_scope.is_none(),
        "still armed by no search"
    );
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 0)
    );
    assert_eq!(
        h.state().find.selection_scope.map(|(_, _, s, e)| (s, e)),
        Some((TextPosition::new(0, 0), TextPosition::new(0, 5))),
        "the search armed the block"
    );
}

/// Wrap off: after Replace All, Find Next starts from the block's first match
/// instead of reporting not found.
#[test]
fn test_find_e2e_scope_replace_all_then_next_wraps_off_finds_first_match_inside() {
    let mut h = harness();
    find_setup(&mut h, "ab ab\nzz", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    h.state_mut().settings.search_wrap_around = false;
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 5));
    h.state_mut().find.replacement = "ab!".into();
    h.state_mut().replace_all();
    h.run_steps(3);
    assert_eq!(text(&mut h), "ab! ab!\nzz");
    assert_eq!(h.state().find.live.scope_total, Some(2));
    assert!(
        h.state_mut().find_next(false),
        "Find Next must find the first match inside the block"
    );
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 0)
    );
    assert_eq!(
        h.state().doc().editor.selection.end(),
        TextPosition::new(0, 2)
    );
}

/// A replacement that itself contains the query must not make the scope grow
/// on every Replace: the caret the replacement leaves behind is the search
/// start, so the query inside the replacement is not re-found and Find Next
/// (wrap off) reports not found.
#[test]
fn test_find_e2e_scope_replacement_containing_the_query_does_not_grow_forever() {
    let mut h = harness();
    find_setup(&mut h, "a\nzz", "a");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    h.state_mut().settings.search_wrap_around = false;
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 1));
    h.state_mut().find.replacement = "aa".into();
    assert!(h.state_mut().find_next(false));
    h.state_mut().replace_once();
    h.run_steps(2);
    assert_eq!(text(&mut h), "aa\nzz");
    // The replace re-arms the grown scope (0,0)-(0,2) synchronously, but the
    // Find Next that follows the replace finds nothing after the caret inside
    // it and — like any not-found press — ends the scope right away.
    assert!(
        h.state().find.selection_scope.is_none(),
        "the not-found search inside the grown scope ends it"
    );
    assert!(
        !h.state_mut().find_next(false),
        "nothing after the caret inside the scope: not found, no endless growth"
    );
    assert!(h.state().find.selection_scope.is_none());
    h.run_steps(2);
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
}

/// A new user selection RESETS the highlighted range; the next Find Next
/// arms the new block and searches inside it.
#[test]
fn test_find_e2e_scope_selection_new_selection_resets_the_scope_and_next_arms_the_new_block() {
    let mut h = harness();
    find_setup(&mut h, "ab ab\nab ab", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 5));
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 0)
    );
    assert!(
        h.state().find.selection_scope.is_some(),
        "armed by the search"
    );
    // The user makes a new selection on line 1: the old range resets.
    user_select(&mut h, TextPosition::new(1, 0), TextPosition::new(1, 5));
    h.run_steps(2);
    assert!(
        h.state().find.selection_scope.is_none(),
        "the new selection reset the remembered range"
    );
    assert!(
        h.state().tabs[h.state().active].view.find_scope.is_none(),
        "the old yellow is gone (a bare selection arms nothing)"
    );
    // The next Find Next arms the new block and searches inside it.
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(1, 0)
    );
    assert_eq!(h.state().doc().editor.selected_text(), "ab");
    assert_eq!(
        h.state().find.selection_scope.map(|(_, _, s, e)| (s, e)),
        Some((TextPosition::new(1, 0), TextPosition::new(1, 5))),
        "the new block is the scope"
    );
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(1, 3)
    );
}

/// Wrap on: presses advance inside the scope, the wrap press ends it, and a
/// later press reports NOT FOUND — with no range there is no whole-file
/// fallback.
#[test]
fn test_find_e2e_scope_selection_wrap_on_ends_on_the_wrap_press() {
    let mut h = harness();
    // Matches: (0,0) outside, (1,2) inside the scope, (2,0) outside. The scope
    // holds a single match so the press after the wrap cannot accidentally
    // land on another in-range match: the not-found outcome is provable.
    find_setup(&mut h, "ab\nx ab\nab\nzz", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    user_select(&mut h, TextPosition::new(1, 0), TextPosition::new(1, 6));
    h.state_mut().settings.search_wrap_around = true;
    // Press 1 walks the scope's match.
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(1, 2),
        "press 1 inside the scope"
    );
    assert!(h.state().find.selection_scope.is_some());
    // Press 2 wraps inside the scope: it lands back on the same match and
    // ends the scope (every match inside has been seen).
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(1, 2),
        "the wrap press lands on the scope's first match"
    );
    assert!(
        h.state().find.selection_scope.is_none(),
        "the wrap press ends the scope"
    );
    // Press 3: the scope ended on the wrap, and no user selection happened
    // since — the press reports NOT FOUND, it never searches the whole file.
    let before = h.state().doc().editor.selection.clone();
    assert!(
        !h.state_mut().find_next(false),
        "no range: not found, no whole-file fallback"
    );
    assert_eq!(
        h.state().doc().editor.selection,
        before,
        "the selection stays on the scope's match"
    );
    assert!(h.state().find.selection_scope.is_none());
    h.state_mut().confirm = None;
}

/// The selection scope survives frames with the find window closed: Find Next
/// (F3 / menu / macro) still runs with the window closed and must not lose the
/// remembered bounds to a per-frame reset.
#[test]
fn test_find_e2e_scope_selection_survives_find_next_with_window_closed() {
    let mut h = harness();
    find_setup(&mut h, "x ab\nab\nab x", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    user_select(&mut h, TextPosition::new(1, 0), TextPosition::new(2, 4));
    h.state_mut().settings.search_wrap_around = true;
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(1, 0)
    );
    // Frames pass with the window closed; the scope must keep working.
    h.state_mut().find.visible = false;
    h.run_steps(3);
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(2, 0)
    );
    // The third press wraps inside the scope and ends it.
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(1, 0),
        "wraps inside the selection"
    );
    assert_eq!(
        h.state().find.info.as_deref(),
        Some("已從另一端繼續搜尋"),
        "the third press is the wrap press"
    );
    assert!(
        h.state().find.selection_scope.is_none(),
        "the wrap press ends the scope even with the window closed"
    );
    h.run_steps(2);
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
}

/// Switching to another tab forgets the remembered bounds: the new tab is not
/// searched with the old tab's range, and no range means NOT FOUND — no
/// whole-file fallback.
#[test]
fn test_find_e2e_scope_selection_forgotten_after_switching_tabs() {
    let mut h = harness();
    find_setup(&mut h, "ab\nab\nab", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 4));
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 0)
    );
    second_tab(&mut h, "ab\nab\nab\nab");
    h.state_mut().activate(1);
    // The staleness drop runs inside find_next itself (document id check), so
    // no frame is needed. The stale bounds are gone; nothing may be armed
    // (no user selection on this tab), so the press is not found.
    let before = h.state().doc().editor.selection.clone();
    assert!(
        !h.state_mut().find_next(false),
        "stale bounds dropped: not found, no whole-file search"
    );
    assert_eq!(h.state().doc().editor.selection, before);
    assert!(h.state().find.selection_scope.is_none());
    h.run_steps(2);
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
    h.state_mut().confirm = None;
}

/// An edit to the document forgets the remembered bounds: the next Find Next
/// reports NOT FOUND instead of searching the new document (no whole-file
/// fallback, nothing selected).
#[test]
fn test_find_e2e_scope_selection_forgotten_after_an_edit() {
    let mut h = harness();
    find_setup(&mut h, "zz\nab ab\nend", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    user_select(&mut h, TextPosition::new(1, 0), TextPosition::new(1, 5));
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(1, 0)
    );
    let s = h.state_mut();
    s.doc_mut().editor.set_text("new\nnew\nab ab\nend");
    s.doc_mut().version += 1;
    h.run_steps(2);
    let before = h.state().doc().editor.selection.clone();
    assert!(
        !h.state_mut().find_next(false),
        "stale bounds dropped: not found, no whole-file search"
    );
    assert_eq!(h.state().doc().editor.selection, before);
    assert!(h.state().find.selection_scope.is_none());
    h.run_steps(2);
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
    h.state_mut().confirm = None;
}

/// A block selection made after a remembered scope drops that scope: the next
/// Find Next reports NOT FOUND (a block selection is no scope, and there is
/// no whole-file fallback).
#[test]
fn test_find_e2e_scope_selection_block_selection_is_no_scope() {
    let mut h = harness();
    // Matches on lines 0, 1 and 3; the remembered scope below covers lines 0-1.
    find_setup(&mut h, "ab cd\nab\nzz\nab", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(1, 2));
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 0),
        "a scope is now remembered for lines 0-1"
    );
    // Make a block selection over column 0 of lines 0-2 (a user action, so it
    // consumes the flag; a block selection is still no usable scope).
    let s = h.state_mut();
    s.doc_mut()
        .editor
        .select_range(TextPosition::new(0, 0), TextPosition::new(0, 0));
    s.doc_mut()
        .editor
        .update_block_selection(TextPosition::new(2, 0), 0);
    s.tab_mut().view.user_selected = true;
    assert!(
        h.state().doc().editor.selection.is_block(),
        "precondition: the selection is a block"
    );
    h.state_mut().settings.search_wrap_around = true;
    h.run_steps(2);
    let before = h.state().doc().editor.selection.clone();
    assert!(
        !h.state_mut().find_next(false),
        "the dropped scope is not replaced by a whole-file search"
    );
    assert_eq!(
        h.state().doc().editor.selection,
        before,
        "the block selection is untouched"
    );
    assert!(h.state().find.selection_scope.is_none());
    h.state_mut().confirm = None;
}

/// An Alt+Shift+Arrow block selection is keyboard input: alone it keeps the
/// highlighted range (no user-selection flag), and the next search finishes
/// the scope and does not re-arm it (a block selection is no scope).
#[test]
fn test_find_e2e_scope_block_selection_via_keyboard_keeps_the_range_until_the_next_search() {
    let mut h = harness();
    find_setup(&mut h, "ab cd\nab\nzz", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    h.state_mut().settings.search_wrap_around = false;
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 5));
    h.run_steps(2);
    h.get_by_label("下一個").click();
    h.run_steps(2);
    let r = (TextPosition::new(0, 0), TextPosition::new(0, 5));
    assert_eq!(
        h.state().tabs[h.state().active].view.find_scope,
        Some(r),
        "the yellow range is armed"
    );
    // Keyboard block selection: focus the editor without a click (a click
    // would reset the range — that is the flag path, not the keyboard path).
    let editor = crate::app::view::editor_id(h.state().doc().id);
    h.ctx.memory_mut(|m| m.request_focus(editor));
    h.run_steps(2);
    // macOS block selection also needs ⌘ (see `view::input::key_to_action`).
    let mac = cfg!(target_os = "macos");
    let mods = egui::Modifiers {
        alt: true,
        shift: true,
        command: mac,
        mac_cmd: mac,
        ..egui::Modifiers::default()
    };
    h.key_press_modifiers(mods, Key::ArrowRight);
    h.run_steps(2);
    assert!(
        h.state().doc().editor.selection.is_block(),
        "precondition: the keyboard made a block selection"
    );
    assert!(
        h.state().find.selection_scope.is_some(),
        "a keyboard block selection does not reset the range"
    );
    assert_eq!(
        h.state().tabs[h.state().active].view.find_scope,
        Some(r),
        "the yellow range is still shown"
    );
    // The next search finishes the scope (a block selection is no scope) and
    // does not re-arm it: with no range left the press reports NOT FOUND.
    let before = h.state().doc().editor.selection.clone();
    assert!(!h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection,
        before,
        "the block selection is untouched by the not-found press"
    );
    assert!(h.state().find.selection_scope.is_none());
    h.run_steps(2);
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
    h.state_mut().confirm = None;
}

// ── Group D2: view state driving the highlight painting ─────────────────────

/// After Find Next inside a "Selected text" scope the view still remembers the
/// user's original selection, so it stays painted.
#[test]
fn test_find_e2e_view_keeps_scope_selection_visible_after_find_next() {
    let mut h = harness();
    find_setup(&mut h, "x ab\nab\nab x", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    user_select(&mut h, TextPosition::new(1, 0), TextPosition::new(2, 4));
    h.run_steps(2);
    // Selecting alone arms nothing; the first Find Next arms the block.
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(1, 0)
    );
    h.run_steps(2);
    assert_eq!(
        h.state().tabs[h.state().active].view.find_scope,
        Some((TextPosition::new(1, 0), TextPosition::new(2, 4)))
    );
    // Find Next selects the first match inside the scope; the remembered scope
    // survives so the original selection stays painted.
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(2, 0)
    );
    h.run_steps(2);
    assert_eq!(
        h.state().tabs[h.state().active].view.find_scope,
        Some((TextPosition::new(1, 0), TextPosition::new(2, 4)))
    );
}

/// Closing the find window clears the scope view state.
#[test]
fn test_find_e2e_view_clears_scope_when_window_closed() {
    let mut h = harness();
    find_setup(&mut h, "x ab\nab\nab x", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    user_select(&mut h, TextPosition::new(1, 0), TextPosition::new(2, 4));
    h.run_steps(2);
    // The first Find Next arms the block (a bare selection arms nothing).
    assert!(h.state_mut().find_next(false));
    h.run_steps(2);
    assert_eq!(
        h.state().tabs[h.state().active].view.find_scope,
        Some((TextPosition::new(1, 0), TextPosition::new(2, 4)))
    );
    h.state_mut().find.visible = false;
    h.run_steps(2);
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
}

/// The scope selection is only remembered under the "Selected text" scope.
#[test]
fn test_find_e2e_view_scope_absent_under_current_file_scope() {
    let mut h = harness();
    find_setup(&mut h, "ab\nab", "ab");
    h.state_mut()
        .doc_mut()
        .editor
        .select_range(TextPosition::new(0, 0), TextPosition::new(1, 2));
    h.run_steps(2);
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
}

// ── Group E: replace once ────────────────────────────────────────────────────

/// Replace Once replaces the selected match and selects the next one.
#[test]
fn test_find_e2e_replace_once_replaces_selection_and_moves_to_next() {
    let mut h = harness();
    find_setup(&mut h, "ab ab ab", "ab");
    h.state_mut().find.replacement = "X".into();
    assert!(h.state_mut().find_next(false));
    h.state_mut().replace_once();
    assert_eq!(text(&mut h), "X ab ab");
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 2),
        "the next match is selected"
    );
    assert_eq!(h.state().doc().editor.selected_text(), "ab");
}

/// Replace Once with a non-whole-match selection changes nothing and finds the
/// next whole match instead.
#[test]
fn test_find_e2e_replace_once_skips_when_selection_is_not_a_whole_match() {
    let mut h = harness();
    find_setup(&mut h, "ab ab ab", "ab");
    h.state_mut().find.replacement = "X".into();
    h.state_mut()
        .doc_mut()
        .editor
        .select_range(TextPosition::new(0, 1), TextPosition::new(0, 4));
    h.state_mut().replace_once();
    assert_eq!(text(&mut h), "ab ab ab", "nothing replaced");
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 6),
        "the next whole match is selected"
    );
}

/// Replace Once does nothing on a read-only document.
#[test]
fn test_find_e2e_replace_once_does_nothing_on_read_only() {
    let mut h = harness();
    find_setup(&mut h, "ab ab", "ab");
    h.state_mut().find.replacement = "X".into();
    assert!(h.state_mut().find_next(false));
    h.state_mut().tabs[0].doc.read_only = true;
    h.state_mut().replace_once();
    assert_eq!(text(&mut h), "ab ab");
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 0)
    );
    assert_eq!(
        h.state().doc().editor.selection.end(),
        TextPosition::new(0, 2)
    );
}

// ── Group B3: "Selected text" scope — wrap-off movement and the scoped count ─

/// The status bar text the app currently shows (empty when nothing is set).
fn status_text(h: &mut Harness<'static, App>) -> String {
    h.state().status.clone().map(|(s, _)| s).unwrap_or_default()
}

/// With wrap-around off, Previous from the whole selection lands on the
/// scope's last match and Next on its first; focus stays in the query box.
#[test]
fn test_find_e2e_scope_selection_wrap_off_next_previous_work_from_whole_selection() {
    let mut h = harness();
    find_setup(&mut h, "ab\nab\nzz\nab\nab", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    h.state_mut().settings.search_wrap_around = false;
    let (r0, r1) = (TextPosition::new(1, 0), TextPosition::new(4, 0));
    user_select(&mut h, r0, r1);
    h.run_steps(2);
    // Matches on lines 1 and 3 are inside R=(1,0)-(4,0); lines 0 and 4 are outside.
    // Selecting alone never arms the scope, so the scoped count appears only at
    // the first press.
    assert_eq!(h.state().find.live.scope_total, None);
    let qid = h.state().find.query_edit_id.unwrap();
    h.ctx.memory_mut(|m| m.request_focus(qid));
    h.run_steps(2);
    // Part A: Previous first, from the whole-selection state.
    h.get_by_label("上一個").click();
    h.run_steps(2);
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(3, 0),
        "Previous lands on the scope's LAST match"
    );
    assert_eq!(
        h.state().tabs[h.state().active].view.find_scope,
        Some((r0, r1))
    );
    assert_eq!(
        h.ctx.memory(|m| m.focused()),
        Some(qid),
        "focus stays in the query box after 上一個"
    );
    assert!(
        !status_text(&mut h).contains("找不到"),
        "Previous from the whole selection must find a match"
    );
    assert_eq!(
        h.state().find.live.scope_current,
        Some(2),
        "(3,0) is the second scoped match"
    );
    // Part B: Next first, from a fresh whole-selection state (the previous
    // press replaced the selection with the found match): the user re-selects
    // R — the re-selection RESETS the old range and arms nothing by itself.
    user_select(&mut h, r0, r1);
    h.run_steps(2);
    assert!(
        h.state().tabs[h.state().active].view.find_scope.is_none(),
        "a bare re-selection arms nothing"
    );
    h.get_by_label("下一個").click();
    h.run_steps(2);
    assert_eq!(
        h.state().tabs[h.state().active].view.find_scope,
        Some((r0, r1)),
        "the Next press armed the re-selected R"
    );
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(1, 0),
        "Next lands on the scope's FIRST match"
    );
    assert_eq!(
        h.state().find.live.scope_current,
        Some(1),
        "(1,0) is the first scoped match"
    );
    assert_eq!(
        h.ctx.memory(|m| m.focused()),
        Some(qid),
        "focus stays in the query box after 下一個"
    );
}

/// With wrap-around off there is no match before the scope's first one:
/// Previous reports not found and leaves the selection alone.
#[test]
fn test_find_e2e_scope_selection_wrap_off_previous_before_first_match_finds_nothing() {
    let mut h = harness();
    find_setup(&mut h, "ab\nab\nzz\nab\nab", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    h.state_mut().settings.search_wrap_around = false;
    let (r0, r1) = (TextPosition::new(1, 0), TextPosition::new(4, 0));
    user_select(&mut h, r0, r1);
    let qid = h.state().find.query_edit_id.unwrap();
    h.ctx.memory_mut(|m| m.request_focus(qid));
    h.run_steps(2);
    h.get_by_label("下一個").click();
    h.run_steps(2);
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(1, 0)
    );
    assert_eq!(
        h.state().doc().editor.selection.end(),
        TextPosition::new(1, 2)
    );
    h.get_by_label("上一個").click();
    h.run_steps(2);
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(1, 0),
        "no earlier match inside the scope: the selection is untouched"
    );
    assert_eq!(
        h.state().doc().editor.selection.end(),
        TextPosition::new(1, 2)
    );
    assert!(
        status_text(&mut h).contains("找不到"),
        "wrap off: Previous before the scope's first match reports not found"
    );
    // The not-found press has run through the whole range: the scope ends.
    assert!(
        h.state().find.selection_scope.is_none(),
        "the not-found Previous ends the scope"
    );
    h.run_steps(2);
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
}

/// The scope happens to be exactly one match: the first Next selects it
/// (starting from the scope's start), the second Next fails instead of
/// resting on the same match forever, and that not-found press ends the scope.
#[test]
fn test_find_e2e_scope_selection_scope_equal_to_one_match_moves_on() {
    let mut h = harness();
    find_setup(&mut h, "ab\nzz", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    h.state_mut().settings.search_wrap_around = false;
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 2));
    h.run_steps(2);
    assert!(h.state_mut().find_next(false), "first Next finds the match");
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 0)
    );
    assert_eq!(
        h.state().doc().editor.selection.end(),
        TextPosition::new(0, 2)
    );
    assert!(
        !h.state_mut().find_next(false),
        "wrap off: the scope must not rest on itself forever"
    );
    assert!(
        h.state().find.selection_scope.is_none(),
        "the not-found press ends the scope"
    );
    h.run_steps(2);
    assert_eq!(h.state().find.live.scope_total, None);
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
}

/// The live count under the "Selected text" scope covers only matches inside
/// the selection; the whole-document total stays cached but is not shown.
#[test]
fn test_find_e2e_scope_selection_count_excludes_matches_outside_the_scope() {
    let mut h = harness();
    find_setup(&mut h, "ab\nab\nab", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    user_select(&mut h, TextPosition::new(1, 0), TextPosition::new(1, 2));
    h.run_steps(3);
    // Selecting alone arms nothing; the first Find Next arms the block (and
    // lands on its only match, which is also the whole live selection).
    assert!(h.state_mut().find_next(false));
    h.run_steps(3);
    assert_eq!(
        h.state().find.live.total,
        3,
        "whole-document count is cached"
    );
    assert_eq!(h.state().find.live.scope_total, Some(1));
    // The selection (1,0)-(1,2) exactly covers the one scoped match, so the label takes
    // the "i / n" form: "1 / 1" (scoped), never a whole-document "共 3 個符合" or a
    // "2 / 3"-style unscoped rank.
    assert!(
        h.query_by_label("1 / 1").is_some(),
        "the label counts only matches inside the scope"
    );
    assert!(
        h.query_by_label("共 3 個符合").is_none(),
        "the whole-document count is not shown under the selection scope"
    );
    assert!(
        h.query_by_label("2 / 3").is_none(),
        "the unscoped rank is not shown under the selection scope"
    );
}

/// Enter in the replacement box means Replace and keeps focus there: two presses replace
/// two matches (regression: focus must not jump to the query box and turn Enter into
/// Find Next).
#[test]
fn test_find_e2e_replace_box_enter_twice_replaces_twice_and_keeps_focus() {
    let mut h = harness();
    find_setup(&mut h, "ab ab ab", "ab");
    h.state_mut().find.replacement = "X".into();
    h.state_mut().find.replace = true;
    h.run_steps(2);
    // replace_once only replaces a selection that already covers a whole match,
    // so park the caret on the first match the way the user would.
    h.state_mut().pending.push(C::FindNext);
    h.run_steps(2);
    let rid = h.state().find.replace_edit_id.unwrap();
    h.ctx.memory_mut(|m| m.request_focus(rid));
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(
        text(&mut h),
        "X X ab",
        "two Enter presses replace two matches"
    );
    assert_eq!(
        h.ctx.memory(|m| m.focused()),
        Some(rid),
        "focus never left the replacement box"
    );
}

/// With the query box focused (never the editor), Find Next scrolls a match
/// deep inside the scope into view.
#[test]
fn test_find_e2e_scope_selection_scrolls_to_match_with_focus_in_find_window() {
    let mut h = harness();
    let mut doc = vec!["zz"; 400].join("\n");
    doc.replace_range(250 * 3..250 * 3 + 2, "ab");
    doc.replace_range(260 * 3..260 * 3 + 2, "ab");
    find_setup(&mut h, &doc, "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    h.state_mut().settings.search_wrap_around = true;
    user_select(&mut h, TextPosition::new(240, 0), TextPosition::new(270, 0));
    let qid = h.state().find.query_edit_id.unwrap();
    h.ctx.memory_mut(|m| m.request_focus(qid));
    h.run_steps(2);
    // Making the scope selection visible scrolled near its end; park the view back at
    // the top so the match on line 250 is off screen before the first 下一個 press.
    h.state_mut().tab_mut().view.top_row = 0;
    h.run_steps(1);
    let top_row_before = h.state().tabs[h.state().active].view.top_row;
    h.get_by_label("下一個").click();
    h.run_steps(3);
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(250, 0)
    );
    assert!(
        h.state().tabs[h.state().active].view.top_row > top_row_before,
        "the editor scrolled to the match although it never had focus (before={:?} after={:?})",
        top_row_before,
        h.state().tabs[h.state().active].view.top_row
    );
}

/// Wrap on: pressing 下一個 repeatedly walks the scoped matches in order, and
/// the press that wraps inside the scope ends it (every match inside has been
/// seen), with the real buttons clicked and frames between.
#[test]
fn test_find_e2e_scope_selection_wrap_on_finishes_on_the_press_that_wraps() {
    let mut h = harness();
    find_setup(&mut h, "x ab\nab\nab x", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    h.state_mut().settings.search_wrap_around = true;
    let (r0, r1) = (TextPosition::new(1, 0), TextPosition::new(2, 4));
    user_select(&mut h, r0, r1);
    let qid = h.state().find.query_edit_id.unwrap();
    h.ctx.memory_mut(|m| m.request_focus(qid));
    for line in [1usize, 2] {
        h.get_by_label("下一個").click();
        h.run_steps(2);
        assert_eq!(
            h.state().doc().editor.selection.start(),
            TextPosition::new(line, 0),
            "Next advances inside the scope"
        );
        assert_eq!(
            h.state().tabs[h.state().active].view.find_scope,
            Some((r0, r1)),
            "the yellow range is still shown at N/N"
        );
        assert!(h.state().find.selection_scope.is_some());
    }
    // Press 3 wraps inside the scope: it lands on the first match and ends
    // the highlighted range.
    h.get_by_label("下一個").click();
    h.run_steps(2);
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(1, 0),
        "the wrap press lands on the scope's first match"
    );
    assert_eq!(
        h.state().find.info.as_deref(),
        Some("已從另一端繼續搜尋"),
        "the wrap press reports the wrap"
    );
    assert!(
        h.state().find.selection_scope.is_none(),
        "the wrap press ends the scope"
    );
    h.run_steps(2);
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
}

// ── Group F: the scope ends when the search runs through it ─────────────────

/// Wrap off: two Next presses walk the two matches inside the scope, the third
/// reports not found — and that press ends the highlighted range.
#[test]
fn test_find_e2e_scope_wrap_off_finishes_when_not_found() {
    let mut h = harness();
    find_setup(&mut h, "ab ab", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    h.state_mut().settings.search_wrap_around = false;
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 5));
    assert!(h.state_mut().find_next(false));
    assert!(h.state_mut().find_next(false));
    assert!(h.state().find.selection_scope.is_some());
    assert!(
        !h.state_mut().find_next(false),
        "wrap off: the third press is not found"
    );
    assert!(
        status_text(&mut h).contains("找不到"),
        "the third press reports not found"
    );
    assert!(
        h.state().find.selection_scope.is_none(),
        "the not-found press ends the scope"
    );
    h.run_steps(2);
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
}

/// Previous finishes the scope symmetrically to Next: wrap off on the press
/// that finds nothing before the first match, wrap on on the press that wraps.
#[test]
fn test_find_e2e_scope_previous_finishes_symmetrically() {
    // Wrap off: the third Previous is not found and ends the scope.
    let mut h = harness();
    find_setup(&mut h, "ab\nab\nzz\nab\nab", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    h.state_mut().settings.search_wrap_around = false;
    let (r0, r1) = (TextPosition::new(1, 0), TextPosition::new(4, 0));
    user_select(&mut h, r0, r1);
    assert!(h.state_mut().find_next(true));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(3, 0)
    );
    assert!(
        h.state().find.selection_scope.is_some(),
        "alive after the first Previous"
    );
    assert!(h.state_mut().find_next(true));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(1, 0)
    );
    assert!(
        h.state().find.selection_scope.is_some(),
        "alive after the second Previous"
    );
    assert!(!h.state_mut().find_next(true));
    assert!(
        h.state().find.selection_scope.is_none(),
        "not-found Previous ends the scope"
    );
    h.run_steps(2);
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());

    // Wrap on: the third Previous wraps inside the scope and ends it.
    let mut h = harness();
    find_setup(&mut h, "ab\nab\nzz\nab\nab", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    h.state_mut().settings.search_wrap_around = true;
    user_select(&mut h, r0, r1);
    assert!(h.state_mut().find_next(true));
    assert!(h.state_mut().find_next(true));
    assert!(h.state().find.selection_scope.is_some());
    assert!(h.state_mut().find_next(true));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(3, 0),
        "the wrap Previous lands on the scope's last match"
    );
    assert_eq!(
        h.state().find.info.as_deref(),
        Some("已從另一端繼續搜尋"),
        "the wrap Previous reports the wrap"
    );
    assert!(
        h.state().find.selection_scope.is_none(),
        "the wrap Previous ends the scope"
    );
    h.run_steps(2);
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
}

/// Replacing the last match inside the scope ends it: the Find Next that
/// follows the second Replace finds nothing and drops the highlighted range —
/// WITHOUT popping the not-found message box (the box is for the user's own
/// presses; only the next Replace press, with no range left, opens it).
#[test]
fn test_find_e2e_scope_replace_last_match_finishes() {
    let mut h = harness();
    find_setup(&mut h, "ab ab", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    h.state_mut().settings.search_wrap_around = false;
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 5));
    h.state_mut().find.replacement = "X".into();
    assert!(h.state_mut().find_next(false));
    h.state_mut().replace_once();
    h.run_steps(2);
    assert!(
        h.state().find.selection_scope.is_some(),
        "alive while a match remains"
    );
    h.state_mut().replace_once();
    assert_eq!(text(&mut h), "X X", "both matches replaced");
    assert!(
        h.state().find.selection_scope.is_none(),
        "replacing the last match ends the scope"
    );
    h.run_steps(2);
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 3),
        "the caret stays after the last replacement"
    );
    // The automatic not-found after the replace is status-only: no box.
    assert!(
        h.state().confirm.is_none(),
        "replacing the last match must not pop the message box"
    );
    assert!(
        h.state()
            .find
            .info
            .as_deref()
            .is_some_and(|i| i.contains("找不到")),
        "the status reports the miss"
    );
    // The USER presses Replace once more: now there is no range, so the box
    // opens.
    h.state_mut().replace_once();
    h.run_steps(2);
    assert!(
        matches!(h.state().confirm, Some(Confirm::Message { .. })),
        "the user's Replace press with no range opens the message box"
    );
    h.state_mut().confirm = None;
}

/// Wrap-on variant: replacing the LAST in-range match makes the automatic
/// Find Next run its wrap pass, find nothing and end the scope — WITHOUT a
/// message box; only the user's further Replace press (no range) opens it.
#[test]
fn test_find_e2e_scope_wrap_on_replace_last_match_finishes_without_a_message_box() {
    let mut h = harness();
    find_setup(&mut h, "ab ab", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    h.state_mut().settings.search_wrap_around = true;
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 5));
    h.state_mut().find.replacement = "X".into();
    assert!(h.state_mut().find_next(false));
    // First replace: a match remains, the automatic Next lands on it normally
    // (no wrap, no box).
    h.state_mut().replace_once();
    h.run_steps(2);
    assert_eq!(text(&mut h), "X ab");
    assert!(h.state().confirm.is_none());
    assert!(h.state().find.selection_scope.is_some());
    // Second replace: it was the last in-range match, so the automatic Next
    // runs its wrap pass, finds nothing and ends the scope — no message box.
    h.state_mut().replace_once();
    assert_eq!(text(&mut h), "X X", "both matches replaced");
    assert!(
        h.state().confirm.is_none(),
        "the wrap pass must not pop the box"
    );
    assert!(
        h.state().find.selection_scope.is_none(),
        "the wrap press ended the scope"
    );
    h.run_steps(2);
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
    assert!(
        h.state()
            .find
            .info
            .as_deref()
            .is_some_and(|i| i.contains("找不到")),
        "the status reports the miss"
    );
    // The USER presses Replace once more: no range, so the box opens.
    h.state_mut().replace_once();
    h.run_steps(2);
    assert_eq!(text(&mut h), "X X", "nothing replaced without a range");
    assert!(
        matches!(h.state().confirm, Some(Confirm::Message { .. })),
        "the user's Replace press with no range opens the message box"
    );
    h.state_mut().confirm = None;
}

/// A freshly selected block that contains no match is armed by the first
/// search and then ends on that not-found press; selecting alone arms nothing.
#[test]
fn test_find_e2e_scope_fresh_block_without_matches_survives_until_searched() {
    let mut h = harness();
    find_setup(&mut h, "ab ab\nzz", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    user_select(&mut h, TextPosition::new(1, 0), TextPosition::new(1, 2));
    h.run_steps(5);
    // Selecting alone arms nothing: the block is just the live selection, and
    // no scope memory exists yet.
    assert_eq!(
        h.state().find.selection_scope.map(|(_, _, s, e)| (s, e)),
        None,
        "a bare selection arms nothing"
    );
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
    // The FIRST search arms the fresh block and searches it: no match inside,
    // so that same not-found press ends the scope.
    assert!(
        !h.state_mut().find_next(false),
        "searching it finds nothing"
    );
    assert!(
        h.state().find.selection_scope.is_none(),
        "the searched block ends the scope on not-found"
    );
    h.run_steps(2);
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
}

/// A new user selection made in the middle of a search resets the old scope;
/// the next Find Next arms the new block and searches inside it.
#[test]
fn test_find_e2e_scope_reselect_then_next_searches_the_new_block() {
    let mut h = harness();
    find_setup(&mut h, "ab ab\nab ab\nzz", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 5));
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 0)
    );
    // The user selects line 1 instead: the old range resets, nothing is armed.
    user_select(&mut h, TextPosition::new(1, 0), TextPosition::new(1, 5));
    h.run_steps(2);
    assert!(h.state().find.selection_scope.is_none());
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
    // The next Find Next arms the new block and searches inside it.
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().find.selection_scope.map(|(_, _, s, e)| (s, e)),
        Some((TextPosition::new(1, 0), TextPosition::new(1, 5))),
        "the new selection is the new scope"
    );
    assert_eq!(
        h.state().tabs[h.state().active].view.find_scope,
        Some((TextPosition::new(1, 0), TextPosition::new(1, 5))),
        "the yellow shows the new block only"
    );
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(1, 0),
        "the search runs inside the new block"
    );
    assert_eq!(
        h.state().doc().editor.selection.end(),
        TextPosition::new(1, 2)
    );
}

/// The real reproduction of the user's report: dragging a new selection in the
/// middle of a search resets the old range (no poisoned intermediate state),
/// and the next Find Next arms the dragged block and searches inside it.
#[test]
fn test_find_e2e_scope_reselect_by_drag_makes_the_new_block_the_scope() {
    use eframe::egui;
    let mut h = harness();
    // Fixed width BEFORE the document is laid out, so `widths.cell_w` matches
    // the layout the coordinate recipe relies on.
    h.state_mut().settings.fixed_width = true;
    find_setup(&mut h, "ab ab\nab ab\nzz", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 5));
    let qid = h.state().find.query_edit_id.unwrap();
    h.ctx.memory_mut(|m| m.request_focus(qid));
    h.get_by_label("下一個").click();
    h.run_steps(2);
    h.get_by_label("下一個").click();
    h.run_steps(2);
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 3),
        "precondition: two Next presses inside the old block"
    );
    let (rect, cell_w, row_h) = {
        let s = h.state_mut();
        let rect = s.tab_mut().view.text_rect;
        let row_h = (s.widths.text_h * s.settings.line_spacing.clamp(100, 250) as f32 / 100.0)
            .round()
            .max(1.0);
        (rect, s.widths.cell_w, row_h)
    };
    let y = |row: f32| rect.top() + row * row_h + 4.0;
    let x = |col: f32| rect.left() + col * cell_w;
    // Drag on line 1 from col 2 to col 5, with one intermediate hover: the live
    // selection passes through ranges that contain no complete match.
    h.drag_at(egui::pos2(x(2.0), y(1.0)));
    h.run_steps(1);
    h.hover_at(egui::pos2(x(3.0), y(1.0)));
    h.run_steps(1);
    h.hover_at(egui::pos2(x(5.0), y(1.0)));
    h.run_steps(1);
    h.drop_at(egui::pos2(x(5.0), y(1.0)));
    h.run_steps(2);
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(1, 2),
        "precondition: the drag started at line 1 col 2 (the space)"
    );
    assert_eq!(
        h.state().doc().editor.selection.end(),
        TextPosition::new(1, 5),
        "precondition: the drag ended at line 1 col 5"
    );
    // The drag RESET the old range; a bare selection arms nothing.
    assert!(h.state().find.selection_scope.is_none());
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
    // The next Find Next arms the dragged block and searches inside it.
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().find.selection_scope.map(|(_, _, s, e)| (s, e)),
        Some((TextPosition::new(1, 2), TextPosition::new(1, 5))),
        "the dragged block is the new scope"
    );
    assert_eq!(
        h.state().tabs[h.state().active].view.find_scope,
        Some((TextPosition::new(1, 2), TextPosition::new(1, 5))),
        "the yellow shows the dragged block only"
    );
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(1, 3),
        "the search runs inside the dragged block"
    );
    assert_eq!(
        h.state().doc().editor.selection.end(),
        TextPosition::new(1, 5)
    );
}

/// A programmatic selection that EQUALS the last find result must not re-arm
/// the scope: it is the search's own selection, not a fresh user selection.
/// With no range left, the next Find Next reports NOT FOUND — nothing is
/// searched and nothing changes.
#[test]
fn test_find_e2e_scope_programmatic_selection_does_not_rearm() {
    let mut h = harness();
    find_setup(&mut h, "ab cd\nab\nzz", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 5));
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(0, 0)
    );
    // A programmatic re-selection of the same range (what a macro step or an
    // undo-restored selection looks like to the find code: the range without
    // the user-selection flag). It is EQUAL to the last find result. The armed
    // block from the first search is still alive (no edit happened), so first
    // run it through: with wrap off the second press finds nothing inside and
    // ends the scope.
    h.state_mut().settings.search_wrap_around = false;
    assert!(
        !h.state_mut().find_next(false),
        "the rest of the block has no further match"
    );
    assert!(
        h.state().find.selection_scope.is_none(),
        "the searched block ended the scope on not-found"
    );
    h.state_mut()
        .doc_mut()
        .editor
        .select_range(TextPosition::new(0, 0), TextPosition::new(0, 2));
    h.run_steps(3);
    // The bare re-selection arms nothing by itself; the next Find Next must
    // refuse to arm from it: with no range left it reports NOT FOUND and
    // never falls back to the whole file.
    assert!(h.state().find.selection_scope.is_none());
    let before = h.state().doc().editor.selection.clone();
    assert!(
        !h.state_mut().find_next(false),
        "the programmatic selection cannot arm: not found, no fallback"
    );
    assert_eq!(h.state().doc().editor.selection, before);
    h.run_steps(2);
    assert!(
        h.state().find.selection_scope.is_none(),
        "the programmatic selection did not re-arm the scope"
    );
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
    h.state_mut().confirm = None;
}

/// Select All is a user selection: alone it arms nothing; the next Find Next
/// arms the whole document as the "Selected text" scope.
#[test]
fn test_find_e2e_scope_select_all_then_next_arms_the_whole_document() {
    let mut h = harness();
    find_setup(&mut h, "ab ab\nab", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    h.state_mut().pending.push(C::SelectAll);
    h.run_steps(3);
    assert!(
        h.state().find.selection_scope.is_none(),
        "Select All alone never arms the scope"
    );
    let end = {
        let s = h.state();
        let last = s.doc().editor.lines.len() - 1;
        TextPosition::new(last, s.doc().editor.line_char_count(last))
    };
    assert!(h.state_mut().find_next(false));
    assert_eq!(
        h.state().find.selection_scope.map(|(_, _, s, e)| (s, e)),
        Some((TextPosition::new(0, 0), end)),
        "the Find Next armed the whole document as the scope"
    );
}

/// Under the "Selected text" scope the whole-document count must never be shown:
/// before a search arms the range (and after the search clears it) the count
/// label stays empty, and the armed range's own count appears with the first
/// Find Next.
#[test]
fn test_find_e2e_scope_label_shows_no_whole_document_count_without_a_range() {
    let mut h = harness();
    find_setup(&mut h, "ab ab\nab ab\nab", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 5));
    h.run_steps(3);
    assert!(
        h.query_by_label("共 3 個符合").is_none(),
        "the whole-document count is not shown under the selection scope"
    );
    assert!(h.query_by_label("1 / 2").is_none());
    h.get_by_label("下一個").click();
    h.run_steps(2);
    assert!(
        h.query_by_label("1 / 2").is_some(),
        "the armed range's own count shows after the first search"
    );
}

/// While the yellow range is shown, a single click in the editor clears it (a
/// click is the first step of an edit); keyboard selection changes — a
/// Shift+Arrow extension — leave the range alone.
#[test]
fn test_find_e2e_scope_click_in_editor_clears_the_highlighted_range() {
    use eframe::egui;
    let mut h = harness();
    find_setup(&mut h, "ab ab\nab ab\nzz", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 5));
    h.run_steps(2);
    h.get_by_label("下一個").click();
    h.run_steps(2);
    assert_eq!(
        h.state().tabs[h.state().active].view.find_scope,
        Some((TextPosition::new(0, 0), TextPosition::new(0, 5))),
        "the yellow range is shown"
    );
    let (rect, cell_w, row_h) = {
        let s = h.state_mut();
        let rect = s.tab_mut().view.text_rect;
        let row_h = (s.widths.text_h * s.settings.line_spacing.clamp(100, 250) as f32 / 100.0)
            .round()
            .max(1.0);
        (rect, s.widths.cell_w, row_h)
    };
    // A plain single click on line 2 (col 1), which has no match.
    let click = egui::pos2(rect.left() + 1.0 * cell_w, rect.top() + 2.0 * row_h + 4.0);
    h.hover_at(click);
    h.run_steps(1);
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: click,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::default(),
        });
    }
    h.run_steps(2);
    assert!(
        h.state().doc().editor.selection.is_empty(),
        "the click collapsed the selection to a caret"
    );
    assert!(
        h.state().find.selection_scope.is_none(),
        "the click cleared the highlighted range"
    );
    h.run_steps(2);
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
    // With the range cleared and the click's caret selection already consumed
    // (an empty selection arms nothing), the press is NOT FOUND: no whole-file
    // fallback, nothing is selected.
    let before = h.state().doc().editor.selection.clone();
    assert!(
        !h.state_mut().find_next(false),
        "no range after the click: not found, no whole-file fallback"
    );
    assert_eq!(h.state().doc().editor.selection, before);
    assert!(h.state().find.selection_scope.is_none());
    h.state_mut().confirm = None;

    // The keyboard analogue: a click (above) gives the editor focus and reset
    // the range; a keyboard selection plus the next search arms a fresh one,
    // and further keyboard selection changes — an arrow key among them — leave
    // the range alone.
    let click2 = egui::pos2(rect.left() + 1.0 * cell_w, rect.top() + 1.0 * row_h + 4.0);
    h.hover_at(click2);
    h.run_steps(1);
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: click2,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::default(),
        });
    }
    h.run_steps(2);
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(1, 1),
        "the click parked the caret on line 1 (the editor now has focus)"
    );
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    for _ in 0..4 {
        h.key_press_modifiers(shift, Key::ArrowRight);
    }
    h.run_steps(2);
    assert_eq!(
        (
            h.state().doc().editor.selection.start(),
            h.state().doc().editor.selection.end()
        ),
        (TextPosition::new(1, 1), TextPosition::new(1, 5)),
        "the keyboard selection is in place"
    );
    assert!(h.state_mut().find_next(false), "the search arms the block");
    assert_eq!(
        h.state().doc().editor.selection.start(),
        TextPosition::new(1, 3),
        "the search runs inside the keyboard-selected block"
    );
    h.run_steps(2);
    assert_eq!(
        h.state().tabs[h.state().active].view.find_scope,
        Some((TextPosition::new(1, 1), TextPosition::new(1, 5))),
        "the yellow range is armed"
    );
    // A Shift+ArrowLeft extension (a keyboard selection change) must not reset
    // the range.
    h.key_press_modifiers(shift, Key::ArrowLeft);
    h.run_steps(2);
    assert!(
        h.state().find.selection_scope.is_some(),
        "an arrow key does not clear the highlighted range"
    );
    assert_eq!(
        h.state().tabs[h.state().active].view.find_scope,
        Some((TextPosition::new(1, 1), TextPosition::new(1, 5))),
        "the yellow range is still shown after an arrow key"
    );
}

/// With scope = Selected text and only a caret (no selection, none pending),
/// Next reports NOT FOUND in a message box: no whole-file fallback, and the
/// live selection is untouched.
#[test]
fn test_find_e2e_scope_next_without_a_range_is_not_found_no_fallback() {
    let mut h = harness();
    find_setup(&mut h, "ab ab ab", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    h.state_mut().settings.search_wrap_around = false;
    let before = h.state().doc().editor.selection.clone();
    assert!(
        !h.state_mut().find_next(false),
        "caret only: not found, no whole-file fallback"
    );
    assert_eq!(
        h.state().doc().editor.selection,
        before,
        "the caret is untouched"
    );
    assert!(h.state().find.selection_scope.is_none());
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
    assert!(
        matches!(h.state().confirm, Some(Confirm::Message { .. })),
        "the message box reports the miss"
    );
    h.state_mut().confirm = None;
}

/// A KEYBOARD-made selection after a search never arms the scope: it reaches
/// the find code without the user-selection flag, so the next Find Next has no
/// range and reports NOT FOUND — no whole-file fallback.
#[test]
fn test_find_e2e_scope_keyboard_selection_after_a_search_cannot_arm_the_scope() {
    let mut h = harness();
    find_setup(&mut h, "ab\nzz ab\nab", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    // The user makes a keyboard selection of line 1 (no user-selection flag,
    // exactly as real keys do): keys alone arm nothing.
    h.state_mut()
        .doc_mut()
        .editor
        .select_range(TextPosition::new(1, 0), TextPosition::new(1, 5));
    h.run_steps(2);
    assert!(
        h.state().find.selection_scope.is_none(),
        "keys alone arm nothing"
    );
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
    // The next Find Next has no range and the keyboard selection cannot arm
    // one: not found, no whole-file fallback, the selection is untouched.
    let before = h.state().doc().editor.selection.clone();
    assert!(
        !h.state_mut().find_next(false),
        "keyboard selection cannot arm: not found, no fallback"
    );
    assert_eq!(h.state().doc().editor.selection, before);
    assert!(h.state().find.selection_scope.is_none());
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
    assert!(
        matches!(h.state().confirm, Some(Confirm::Message { .. })),
        "the message box reports the miss"
    );
    h.state_mut().confirm = None;
}

/// The block Replace All left selected is programmatic: when the scope later
/// ends (zero matches left), a Find Next must not re-arm the scope from that
/// re-selected block — with no range left it reports NOT FOUND.
#[test]
fn test_find_e2e_scope_replace_block_does_not_arm_on_next() {
    let mut h = harness();
    find_setup(&mut h, "ab ab\nzz", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 5));
    h.state_mut().find.replacement = "X".into();
    h.state_mut().replace_all();
    h.run_steps(3);
    assert_eq!(text(&mut h), "X X\nzz", "both matches replaced");
    assert!(
        h.state().find.selection_scope.is_none(),
        "zero matches left inside: the scope is finished"
    );
    // No range first: the press reports not-found and no scope was armed from
    // the Replace block.
    assert!(
        !h.state_mut().find_next(false),
        "no range: nothing left to find"
    );
    assert!(
        h.state().find.selection_scope.is_none(),
        "the Replace block must not arm the scope"
    );
    // With no range left (and none pending), even a query that WOULD match
    // reports not found: the press never falls back to the whole file and no
    // scope was armed from the Replace block.
    h.state_mut().find.query = "X".into();
    h.run_steps(2);
    assert!(
        !h.state_mut().find_next(false),
        "no range: not found, no whole-file search"
    );
    assert!(h.state().find.selection_scope.is_none());
    h.state_mut().confirm = None;
    h.run_steps(2);
    assert!(
        h.state().find.selection_scope.is_none(),
        "the Replace block did not arm the scope"
    );
}

/// Pressing Replace while the live selection is a match OUTSIDE the armed
/// scope must not replace that match, and the scope's end must not be
/// re-computed from the out-of-range match end. The Replace press runs the
/// scoped search with its start clamped into the range, so it lands on the
/// range's FIRST match without reporting a wrap — the range survives.
#[test]
fn test_find_e2e_scope_replace_with_a_selection_outside_the_scope_replaces_nothing() {
    let mut h = harness();
    find_setup(&mut h, "ab ab\nab ab", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    h.state_mut().find.replacement = "X".into();
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 5));
    assert!(h.state_mut().find_next(false), "the scope arms and finds");
    // Keyboard-select a match outside the scope (no user-selection flag).
    h.state_mut()
        .doc_mut()
        .editor
        .select_range(TextPosition::new(1, 0), TextPosition::new(1, 2));
    h.run_steps(2);
    h.state_mut().replace_once();
    h.run_steps(2);
    assert_eq!(
        text(&mut h),
        "ab ab\nab ab",
        "the out-of-scope match was not replaced"
    );
    // The scoped search clamped its start into the range: it landed on the
    // range's first match, without a wrap, and the range survives.
    assert_eq!(
        (
            h.state().doc().editor.selection.start(),
            h.state().doc().editor.selection.end()
        ),
        (TextPosition::new(0, 0), TextPosition::new(0, 2)),
        "the search landed on the range's first match"
    );
    assert!(
        h.state().find.selection_scope.is_some(),
        "the range survives: no wrap was reported"
    );
    assert_ne!(
        h.state().find.info.as_deref(),
        Some("已從另一端繼續搜尋"),
        "the clamp must not report a wrap"
    );
    assert_eq!(
        h.state().tabs[h.state().active].view.find_scope,
        Some((TextPosition::new(0, 0), TextPosition::new(0, 5))),
        "the yellow range is still shown"
    );
}

/// Replace All under the "Selected text" scope with no range at all reports
/// NOT FOUND in a message box: it never replaces the whole file.
#[test]
fn test_find_e2e_scope_replace_all_without_a_range_reports_not_found_in_a_message_box() {
    let mut h = harness();
    find_setup(&mut h, "ab ab\nab", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    h.state_mut().find.replacement = "X".into();
    h.state_mut().replace_all();
    assert_eq!(
        text(&mut h),
        "ab ab\nab",
        "nothing replaced without a range"
    );
    assert!(
        matches!(h.state().confirm, Some(Confirm::Message { .. })),
        "the message box reports the miss"
    );
    h.state_mut().confirm = None;
    assert!(h.state().find.selection_scope.is_none());
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
}

/// The Selected-text not-found message box names the query string.
#[test]
fn test_find_e2e_scope_not_found_message_box_lists_the_query() {
    let mut h = harness();
    find_setup(&mut h, "zz zz", "needle");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    assert!(!h.state_mut().find_next(false));
    match &h.state().confirm {
        Some(Confirm::Message { title, text }) => {
            assert_eq!(title, "尋找和取代", "the find window's title");
            assert!(
                text.contains("needle"),
                "the message names the query: {text}"
            );
        }
        _ => panic!("expected a message dialog"),
    }
    h.state_mut().confirm = None;
}

/// A left click on the line-number gutter (a line-selection action that gives
/// the editor focus, like a text click) clears the highlighted range.
#[test]
fn test_find_e2e_scope_gutter_click_clears_the_highlighted_range() {
    use eframe::egui;
    let mut h = harness();
    find_setup(&mut h, "ab ab\nzz\nab", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 5));
    h.run_steps(2);
    h.get_by_label("下一個").click();
    h.run_steps(2);
    assert_eq!(
        h.state().tabs[h.state().active].view.find_scope,
        Some((TextPosition::new(0, 0), TextPosition::new(0, 5))),
        "the yellow range is shown"
    );
    let (rect, row_h) = {
        let s = h.state_mut();
        let rect = s.tab_mut().view.text_rect;
        let row_h = (s.widths.text_h * s.settings.line_spacing.clamp(100, 250) as f32 / 100.0)
            .round()
            .max(1.0);
        (rect, row_h)
    };
    // Left-click the line-number gutter of line 2 (index 1): just left of the
    // text area, past the line numbers' right edge.
    let gutter_click = egui::pos2(rect.left() - 12.0, rect.top() + row_h + 4.0);
    h.hover_at(gutter_click);
    h.run_steps(1);
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: gutter_click,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::default(),
        });
    }
    h.run_steps(2);
    assert!(
        h.state().find.selection_scope.is_none(),
        "the gutter click cleared the highlighted range"
    );
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
}

/// Clicking a fold arrow is a VIEW operation: it toggles the fold but must
/// not clear (or re-arm) the highlighted "Selected text" range.
#[test]
fn test_find_e2e_scope_fold_arrow_click_keeps_the_highlighted_range() {
    use eframe::egui;
    let dir = std::env::temp_dir().join(format!("madedit-scope-fold-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("scope.nut");
    std::fs::write(&file, "func a() {\n    let x = 1;\n}\nab ab\nzz\n").unwrap();
    let mut h = harness();
    h.state_mut().settings.code_folding = true;
    h.state_mut().open_path(&file);
    // Same document content through `find_setup`: keeps the file's syntax (so
    // the foldable block exists) while resetting the find window's state.
    find_setup(&mut h, "func a() {\n    let x = 1;\n}\nab ab\nzz\n", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    user_select(&mut h, TextPosition::new(3, 0), TextPosition::new(3, 5));
    h.run_steps(2);
    h.get_by_label("下一個").click();
    h.run_steps(2);
    let r = (TextPosition::new(3, 0), TextPosition::new(3, 5));
    assert_eq!(
        h.state().tabs[h.state().active].view.find_scope,
        Some(r),
        "the yellow range is shown"
    );
    let (rect, visible_rows) = {
        let s = h.state();
        (
            s.tabs[s.active].view.text_rect,
            s.tabs[s.active].view.visible_rows,
        )
    };
    let row_h = rect.height() / visible_rows.max(1) as f32;
    // Click the fold arrow of line 0 (the marker right of the line numbers,
    // just left of the text area).
    let fold_click = egui::pos2(rect.left() - 12.0, rect.top() + row_h * 0.5);
    h.hover_at(fold_click);
    h.run_steps(1);
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: fold_click,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    h.run_steps(3);
    assert!(
        h.state().tabs[h.state().active].view.has_folds(),
        "the fold arrow toggled the block"
    );
    assert!(
        h.state().find.selection_scope.is_some(),
        "the fold arrow did not clear the scope"
    );
    assert_eq!(
        h.state().tabs[h.state().active].view.find_scope,
        Some(r),
        "the yellow range survives the fold arrow click"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A block (column) selection is user input too: it must consume the
/// user-selection flag while it is alive, so a later Find result (which is
/// programmatic) can never re-arm the scope from itself.
#[test]
fn test_find_e2e_scope_block_selection_consumes_the_user_flag() {
    let mut h = harness();
    find_setup(&mut h, "ab cd\nab", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    // Make a block selection the way the user's input produces it: the block
    // selection plus the user-selection flag (set by Alt+Shift+arrows and by
    // Alt-drag in the input handler).
    {
        let s = h.state_mut();
        s.doc_mut()
            .editor
            .select_range(TextPosition::new(0, 0), TextPosition::new(0, 0));
        s.doc_mut()
            .editor
            .update_block_selection(TextPosition::new(0, 2), 2);
        s.tab_mut().view.user_selected = true;
    }
    h.run_steps(3);
    assert!(
        h.state().find.selection_scope.is_none(),
        "a block selection is no scope: the flag is consumed, nothing re-arms"
    );
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
    // No range (a block selection is no scope, and none may be armed): Find
    // Next reports NOT FOUND — no whole-file fallback, nothing selected.
    let before = h.state().doc().editor.selection.clone();
    assert!(
        !h.state_mut().find_next(false),
        "no range: not found, no whole-file fallback"
    );
    assert_eq!(h.state().doc().editor.selection, before);
    h.run_steps(3);
    assert!(
        h.state().find.selection_scope.is_none(),
        "the programmatic find result must not re-arm the scope"
    );
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
    h.state_mut().confirm = None;
}

/// A right-click acts on the current selection: it must not clear or re-arm
/// the highlighted "Selected text" range (UltraEdit keeps the range too).
#[test]
fn test_find_e2e_scope_right_click_keeps_the_highlighted_range() {
    use eframe::egui;
    let mut h = harness();
    find_setup(&mut h, "ab ab\nzz", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 5));
    h.run_steps(2);
    h.get_by_label("下一個").click();
    h.run_steps(2);
    let r = (TextPosition::new(0, 0), TextPosition::new(0, 5));
    assert_eq!(
        h.state().tabs[h.state().active].view.find_scope,
        Some(r),
        "the yellow range is shown"
    );
    // Right-click on line 1, outside the selection: the caret moves (no user
    // flag), and the editor context menu opens.
    let (rect, row_h) = {
        let s = h.state_mut();
        let rect = s.tab_mut().view.text_rect;
        let row_h = (s.widths.text_h * s.settings.line_spacing.clamp(100, 250) as f32 / 100.0)
            .round()
            .max(1.0);
        (rect, row_h)
    };
    let right_click = egui::pos2(rect.left() + 30.0, rect.top() + row_h + 10.0);
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: right_click,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    h.run_steps(2);
    assert!(
        h.query_all_by(|n| n.label().is_some_and(|l| l.contains("全選")))
            .next()
            .is_some(),
        "the right click opened the editor context menu"
    );
    assert!(
        h.state().find.selection_scope.is_some(),
        "the right click did not clear the scope"
    );
    assert_eq!(
        h.state().tabs[h.state().active].view.find_scope,
        Some(r),
        "the yellow range survives the right click"
    );
    // A further right-click dismisses the opened menu (a press outside the
    // popup closes it) and still touches neither the scope nor the yellow.
    // (Escape is no good here: with no dialog open it closes the find window
    // itself, which is a different feature.)
    let right_click2 = egui::pos2(rect.left() + 34.0, rect.top() + row_h + 10.0);
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: right_click2,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    h.run_steps(2);
    assert!(
        h.state().find.selection_scope.is_some(),
        "dismissing the context menu keeps the scope"
    );
    assert_eq!(h.state().tabs[h.state().active].view.find_scope, Some(r));
}

/// A click made while the window was closed is applied when the scope is next
/// active: the remembered range is cleared, as any selection would be.
#[test]
fn test_find_e2e_scope_click_while_window_closed_then_reopen_clears_the_range() {
    use eframe::egui;
    let mut h = harness();
    find_setup(&mut h, "ab ab\nzz", "ab");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    user_select(&mut h, TextPosition::new(0, 0), TextPosition::new(0, 5));
    h.run_steps(2);
    h.get_by_label("下一個").click();
    h.run_steps(2);
    assert!(h.state().find.selection_scope.is_some());
    // Close the window: the remembered range survives the close.
    h.state_mut().find.visible = false;
    h.run_steps(2);
    assert!(h.state().find.selection_scope.is_some());
    // A real left click in the editor while the window is closed collapses
    // the selection and sets the user flag; the per-frame path consumes it
    // (clearing the stale range and arming the next search) before any
    // visibility check.
    let (rect, row_h) = {
        let s = h.state_mut();
        let rect = s.tab_mut().view.text_rect;
        let row_h = (s.widths.text_h * s.settings.line_spacing.clamp(100, 250) as f32 / 100.0)
            .round()
            .max(1.0);
        (rect, row_h)
    };
    let click = egui::pos2(rect.left() + 30.0, rect.top() + row_h + 10.0);
    h.hover_at(click);
    h.run_steps(1);
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: click,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    h.run_steps(2);
    // Reopen the window: the click made while it was closed is honoured — the
    // stale range is cleared instead of coming back with the yellow.
    h.state_mut().pending.push(C::Replace);
    h.run_steps(3);
    assert!(
        h.state().find.selection_scope.is_none(),
        "the click while closed cleared the remembered range on reopen"
    );
    assert!(h.state().tabs[h.state().active].view.find_scope.is_none());
}

#[test]
fn test_confirm_create_new_enter_creates_file() {
    let p = std::env::temp_dir().join(format!(
        "madedit_ui_create_enter_{}.txt",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&p);
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size([1000.0, 700.0])
        .build_eframe(|cc| App::with_settings(cc, vec![p.clone()], None, quiet_settings(), None));
    h.state_mut().settings.ui_language = crate::core::settings::UiLanguage::ZhTw;
    h.run_steps(3);
    assert!(matches!(h.state().confirm, Some(Confirm::CreateNew { .. })));
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert!(h.state().confirm.is_none(), "Enter should confirm creation");
    assert_eq!(
        h.state().doc().path.as_deref(),
        Some(p.as_path()),
        "new tab should be bound to the requested path"
    );
    let _ = std::fs::remove_file(&p);
}

#[test]
fn test_confirm_enter_triggers_safe_primary_and_not_destructive() {
    let tmp = std::env::temp_dir();
    let pid = std::process::id();

    // 1. ProportionalFont: Enter turns off fixed-width mode.
    let mut h = harness();
    h.state_mut().settings.fixed_width = true;
    h.state_mut().confirm = Some(Confirm::ProportionalFont);
    h.run_steps(3);
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert!(h.state().confirm.is_none());
    assert!(
        !h.state().settings.fixed_width,
        "Enter should accept turning off fixed-width mode"
    );

    // 2. Focus behind a confirmation (e.g. Find bar) is surrendered so Enter still confirms.
    let p_new = tmp.join(format!("madedit_ui_create_focus_{pid}.txt"));
    let _ = std::fs::remove_file(&p_new);
    h.state_mut().pending.push(C::Find);
    h.run_steps(3);
    h.state_mut().confirm = Some(Confirm::CreateNew {
        path: p_new.clone(),
    });
    h.run_steps(3);
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert!(h.state().confirm.is_none());
    assert_eq!(h.state().doc().path.as_deref(), Some(p_new.as_path()));

    // 3. Close: Enter saves a modified backed file and closes the tab.
    let p_close = tmp.join(format!("madedit_ui_close_enter_{pid}.txt"));
    std::fs::write(&p_close, "before").unwrap();
    h.state_mut().open_path(&p_close);
    h.run_steps(2);
    h.state_mut().doc_mut().replace_all_text("after");
    let id = h.state().doc().id;
    h.state_mut().confirm = Some(Confirm::Close {
        ids: vec![id],
        exit: false,
    });
    h.run_steps(3);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert!(h.state().confirm.is_none());
    assert_eq!(std::fs::read_to_string(&p_close).unwrap(), "after");
    assert!(
        h.state().index_of(id).is_none(),
        "saved tab should be closed after Enter"
    );

    // 4. SaveUnmappable: Enter converts to UTF-8 and saves.
    let p_enc = tmp.join(format!("madedit_ui_unmappable_enter_{pid}.txt"));
    std::fs::write(&p_enc, "hello").unwrap();
    h.state_mut().open_path(&p_enc);
    h.run_steps(2);
    h.state_mut().doc_mut().encoding = encoding_rs::BIG5;
    h.state_mut().doc_mut().replace_all_text("hello 😀");
    let id = h.state().doc().id;
    h.state_mut().confirm = Some(Confirm::SaveUnmappable {
        id,
        path: Some(p_enc.clone()),
        message: "unmappable".into(),
    });
    h.run_steps(3);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert!(h.state().confirm.is_none());
    assert_eq!(h.state().doc().encoding, encoding_rs::UTF_8);
    assert_eq!(std::fs::read_to_string(&p_enc).unwrap(), "hello 😀");

    // 5. Destructive-only confirmations must never run on Enter.
    let destructive = [
        Confirm::SaveLossy {
            id,
            path: Some(p_enc.clone()),
        },
        Confirm::OverwriteExternal {
            id,
            path: Some(p_enc.clone()),
        },
        Confirm::ReloadModified { id },
    ];
    for confirm in destructive {
        h.state_mut().confirm = Some(confirm);
        h.run_steps(3);
        h.key_press(Key::Enter);
        h.run_steps(2);
        assert!(
            h.state().confirm.is_some(),
            "Enter must not dismiss or execute a destructive confirmation"
        );
        h.key_press(Key::Escape);
        h.run_steps(2);
        assert!(
            h.state().confirm.is_none(),
            "Escape should cancel destructive confirmation"
        );
    }

    let _ = std::fs::remove_file(&p_new);
    let _ = std::fs::remove_file(&p_close);
    let _ = std::fs::remove_file(&p_enc);
}

/// The node reached by following submenu labels from the top of a menu model.
fn menu_node<'a>(nodes: &'a [super::menus::MenuNode], path: &[&str]) -> &'a super::menus::MenuNode {
    use super::menus::MenuNode;
    let (first, rest) = path.split_first().expect("empty menu path");
    let node = nodes
        .iter()
        .find(|n| n.label() == *first)
        .unwrap_or_else(|| panic!("no menu entry {first:?}"));
    match (node, rest.is_empty()) {
        (_, true) => node,
        (MenuNode::Sub { children, .. }, false) => menu_node(children, rest),
        _ => panic!("{first:?} is not a submenu"),
    }
}

#[test]
fn test_native_menu_model_mirrors_the_menu_bar_without_shortcuts() {
    use super::menus::{MenuAction, MenuNode, flatten, same_shape};
    let mut h = harness();
    h.state_mut().settings.show_line_numbers = false;
    let model = h.state().native_menu_model();
    let titles: Vec<&str> = model.iter().map(|n| n.label()).collect();
    let menus = [
        "檔案", "編輯", "搜尋", "檢視", "巨集", "工具", "視窗", "說明",
    ];
    if cfg!(target_os = "macos") {
        assert_eq!(titles[0], "MadEdit");
        assert_eq!(&titles[1..], menus);
        assert!(matches!(
            menu_node(&model, &["MadEdit", "結束"]),
            MenuNode::Item {
                action: MenuAction::Cmd(C::Exit),
                ..
            }
        ));
    } else {
        assert_eq!(titles, menus);
    }
    // Native menus cannot show egui shortcut text; their key equivalents are separate.
    assert!(flatten(&model).iter().all(|n| match n {
        MenuNode::Item { shortcut, .. } => shortcut.is_empty(),
        _ => true,
    }));
    let line_numbers = &["檢視", "顯示", "顯示行號"];
    assert!(matches!(
        menu_node(&model, line_numbers),
        MenuNode::Item {
            checked: Some(false),
            action: MenuAction::Cmd(C::DisplayLineNumber),
            ..
        }
    ));

    // A state change keeps the shape, so a native menu updates in place.
    h.state_mut().settings.show_line_numbers = true;
    let toggled = h.state().native_menu_model();
    assert!(matches!(
        menu_node(&toggled, line_numbers),
        MenuNode::Item {
            checked: Some(true),
            ..
        }
    ));
    assert!(same_shape(&model, &toggled));
    assert_ne!(model, toggled);

    // A new recent file adds an item: the native menu must be rebuilt.
    h.state_mut().settings.recent_files = vec![std::path::PathBuf::from("/tmp/a_b.txt")];
    let with_recent = h.state().native_menu_model();
    assert!(!same_shape(&toggled, &with_recent));
    assert!(matches!(
        menu_node(&with_recent, &["檔案", "最近使用的檔案", "1 /tmp/a_b.txt"]),
        MenuNode::Item { action: MenuAction::OpenRecent(p), checked: None, .. }
            if p == std::path::Path::new("/tmp/a_b.txt")
    ));
}

#[test]
fn test_menu_actions_apply_the_chosen_value() {
    use super::menus::MenuAction;
    let mut h = harness();
    let ctx = h.ctx.clone();
    let app = h.state_mut();
    app.run_menu_action(&ctx, MenuAction::TabSize(7));
    app.run_menu_action(&ctx, MenuAction::LineSpacing(135));
    app.run_menu_action(&ctx, MenuAction::FontSize(19));
    app.run_menu_action(&ctx, MenuAction::Syntax("Rust".into()));
    let auto = app.settings.auto_check_updates;
    app.run_menu_action(&ctx, MenuAction::AutoCheckUpdates);
    app.run_menu_action(&ctx, MenuAction::Cmd(C::HexMode));
    assert_eq!(app.settings.tab_size, 7);
    assert_eq!(app.settings.line_spacing, 135);
    assert_eq!(app.settings.font_size, 19.0);
    assert_eq!(app.doc().syntax, "Rust");
    assert_eq!(app.settings.auto_check_updates, !auto);
    assert_eq!(app.pending, [C::HexMode]);
}

#[test]
fn test_menu_bar_choice_and_toggle_items_run_from_egui_menus() {
    let mut h = harness();
    let auto = h.state().settings.auto_check_updates;
    h.get_by_label("說明(H)").click();
    h.run_steps(3);
    let mark = if auto { "✔" } else { "　" };
    h.get_by_label(&format!("{mark} 自動檢查更新（每日）"))
        .click();
    h.run_steps(3);
    assert_eq!(h.state().settings.auto_check_updates, !auto);

    h.get_by_label("檢視(V)").click();
    h.run_steps(3);
    h.get_by_label("　 排版").click();
    h.run_steps(3);
    let tab = h.state().settings.tab_size;
    h.get_by_label(&format!("　 Tab 欄數：{tab}")).click();
    h.run_steps(3);
    let other = if tab == 7 { 6 } else { 7 };
    h.get_by_label(&format!("　 {other}")).click();
    h.run_steps(3);
    assert_eq!(h.state().settings.tab_size, other);
}

/// Presses the tab `from`, moves to the left part of the tab `to` and releases there.
fn drag_tab(h: &mut Harness<'static, App>, from: &str, to: &str) {
    let rect = |h: &Harness<'static, App>, name: &str| {
        h.get_by(|n| n.role() == egui::accesskit::Role::Tab && n.label().as_deref() == Some(name))
            .rect()
    };
    let src = rect(h, from).center();
    let dst = rect(h, to).left_center() + egui::vec2(4.0, 0.0);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    h.event(button(src, true));
    h.run_steps(2);
    h.event(Event::PointerMoved(dst));
    h.run_steps(2);
    h.event(button(dst, false));
    h.run_steps(2);
}

/// A Markdown preview tab takes a place in the strip, but not in the list of documents.
#[test]
fn test_dragging_a_tab_past_a_preview_tab_moves_the_right_document() {
    let dir = crate::test_support::TempDir::new("tab-drag-preview");
    let mut h = harness();
    for name in ["one.md", "two.txt", "three.txt"] {
        let path = dir.path().join(name);
        std::fs::write(&path, name).unwrap();
        h.state_mut().open_path(&path);
        h.run_steps(2);
        if name == "one.md" {
            h.state_mut().pending.push(C::PreviewAuto);
            h.run_steps(3);
            let tab = h.state_mut().tab_mut();
            let preview = tab.md_preview.as_mut().unwrap();
            preview.set_placement(super::mdpreview::Placement::Tab);
        }
    }
    h.run_steps(3);
    let names = |h: &Harness<'static, App>| -> Vec<String> {
        let tabs = &h.state().tabs;
        tabs.iter().map(|t| t.doc.display_name()).collect()
    };
    assert_eq!(names(&h), ["one.md", "two.txt", "three.txt"]);
    drag_tab(&mut h, "three.txt", "one.md");
    assert_eq!(names(&h), ["three.txt", "one.md", "two.txt"]);
    assert_eq!(h.state().active, 0);
    drag_tab(&mut h, "two.txt", "one.md");
    assert_eq!(names(&h), ["three.txt", "two.txt", "one.md"]);
    assert_eq!(h.state().active, 0, "dragging does not activate a tab");
}

/// Closing the filtered tab, or one before it, must not leave the filter on a stale index.
#[test]
fn test_closing_tabs_while_the_line_filter_is_on() {
    for close in [0, 1] {
        let mut h = harness();
        h.state_mut().pending.push(C::New);
        h.run_steps(3);
        assert_eq!(h.state().tabs.len(), 2);
        find_setup(&mut h, "keep\nskip\nkeep\nskip", "keep");
        h.state_mut().settings.find_filter_lines = true;
        h.run_steps(3);
        assert!(h.state().tabs[1].view.has_folds());
        let id = h.state().tabs[close].doc.id;
        h.state_mut().request_close(vec![id], false);
        h.run_steps(3);
        assert_eq!(h.state().tabs.len(), 1);
        h.state_mut().settings.find_filter_lines = false;
        h.run_steps(3);
        assert!(!h.state().tabs[0].view.has_folds());
    }
}

/// `\s` must not eat line breaks when only the selection is replaced.
#[test]
fn test_replace_all_in_selection_does_not_join_lines() {
    let mut h = harness();
    find_setup(&mut h, "a  \n\nb  \nc  ", r"\s+$");
    let s = h.state_mut();
    s.settings.search_regex = true;
    s.settings.search_scope = SearchScope::Selection;
    s.doc_mut()
        .editor
        .select_range(TextPosition::new(0, 0), TextPosition::new(2, 3));
    s.tab_mut().view.user_selected = true;
    s.replace_all();
    assert_eq!(s.doc().editor.lines, ["a", "", "b", "c  "]);
}

/// The same for files changed on disk by Replace in Files; CRLF is kept.
#[test]
fn test_replace_in_files_does_not_join_lines() {
    let dir = crate::test_support::TempDir::new("fif-lines");
    let path = dir.path().join("a.txt");
    std::fs::write(&path, "a  \r\n\r\nb  \r\n").unwrap();
    let mut h = harness();
    let s = h.state_mut();
    s.settings.search_regex = true;
    let opts = &mut s.settings.find_in_files;
    opts.directory = dir.path().to_string_lossy().into_owned();
    opts.opened_files_only = false;
    s.start_find_in_files(r"\s+$".into(), Some(String::new()));
    for _ in 0..200 {
        h.run_steps(1);
        if !h.state().fif.running {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "a\r\n\r\nb\r\n");
}

/// Text with line breaks becomes real lines, and later bookmarks move down with their lines.
#[test]
fn test_multi_line_text_replaces_bookmarked_lines_and_column_blocks() {
    let mut h = harness();
    let s = h.state_mut();
    s.doc_mut().editor.set_text("one\ntwo\nthree");
    s.doc_mut().editor.clipboard = "x\ny\n".into();
    s.doc_mut().editor.bookmarks = [0, 2].into();
    s.pending.push(C::BookmarkReplace);
    h.run_steps(3);
    let ed = &h.state().doc().editor;
    assert_eq!(ed.lines, ["x", "y", "two", "x", "y"]);
    assert_eq!(ed.bookmarks, [0, 3].into());

    let mut ed = crate::core::editor::EditorState::from_text("a1z\nb2z\nend");
    ed.bookmarks = [1, 2].into();
    ed.selection =
        crate::core::editor::Selection::new(TextPosition::new(0, 1), TextPosition::new(1, 2));
    super::actions::insert_block(&mut ed, 0, 1, vec!["p\nq".into(), "r".into()]);
    assert_eq!(ed.lines, ["ap", "qz", "brz", "end"]);
    assert_eq!(ed.bookmarks, [2, 3].into());
}

/// eframe runs only `logic` for a hidden window, and egui's clock stands still meanwhile.
#[test]
fn test_autosave_continues_while_the_window_is_hidden() {
    let dir = crate::test_support::TempDir::new("hidden-autosave");
    let path = dir.path().join("a.txt");
    std::fs::write(&path, "old").unwrap();
    let mut h = harness();
    h.state_mut().open_path(&path);
    h.run_steps(3);
    let ctx = h.ctx.clone();
    let s = h.state_mut();
    s.settings.auto_save = true;
    s.settings.auto_save_minutes = 1;
    s.doc_mut().replace_all_text("new");
    let _ = ctx.run_logic(&egui::RawInput::default(), |ctx| s.periodic(ctx));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "old");
    s.ui_clock.1 -= std::time::Duration::from_secs(61);
    let _ = ctx.run_logic(&egui::RawInput::default(), |ctx| s.periodic(ctx));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "new");
}

fn sample_update_release() -> crate::core::update::ReleaseInfo {
    crate::core::update::ReleaseInfo {
        tag: "v9.9.9".into(),
        version: "9.9.9".into(),
        prerelease: false,
        notes: "- Added online update\n- Improved reliability".into(),
        html_url: crate::core::update::RELEASES_URL.into(),
        asset: Some(crate::core::update::ReleaseAsset {
            name: "MadEdit-9.9.9-macOS-arm64.dmg".into(),
            download_url:
                "https://github.com/tenyi/MadEdit/releases/download/v9.9.9/MadEdit-9.9.9-macOS-arm64.dmg"
                    .into(),
            sha256_url: Some(
                "https://github.com/tenyi/MadEdit/releases/download/v9.9.9/MadEdit-9.9.9-macOS-arm64.dmg.sha256"
                    .into(),
            ),
            size: 10 * 1024 * 1024,
        }),
        expected_asset_name: Some("MadEdit-9.9.9-macOS-arm64.dmg".into()),
    }
}

/// Restart-to-update must run the unsaved-changes confirmation first; cancelling it keeps
/// the staged update ready without leaving a stale exit trigger.
#[test]
fn test_update_restart_respects_unsaved_confirmation_and_handoff() {
    use crate::core::update::{ApplyKind, InPlaceApply, InstallTarget, PreparedUpdate};
    use std::sync::{Arc, Mutex};

    let mut h = harness();
    h.state_mut().settings.ui_language = crate::core::settings::UiLanguage::ZhTw;
    let handoff = Arc::new(Mutex::new(None));
    h.state_mut().update_handoff = Some(handoff.clone());

    let apply = InPlaceApply {
        tag: "v9.9.9".into(),
        kind: ApplyKind::MacApp,
        staged_src: std::path::PathBuf::from("/tmp/staging/MadEdit.app"),
        staging_root: std::path::PathBuf::from("/tmp/staging"),
        helper_exe: std::path::PathBuf::from("/tmp/staging/MadEdit.app/Contents/MacOS/MadEdit"),
        install_dst: std::path::PathBuf::from("/Applications/MadEdit.app"),
    };
    h.state_mut().updates.set_test_state(
        sample_update_release(),
        InstallTarget::InPlace {
            kind: ApplyKind::MacApp,
            target: std::path::PathBuf::from("/Applications/MadEdit.app"),
        },
        Some(PreparedUpdate::InPlace(apply.clone())),
    );
    // Dirty document blocks immediate exit.
    h.state_mut().doc_mut().replace_all_text("unsaved text");
    h.state_mut().dialog = Some(Dialog::Update);
    h.run_steps(3);

    h.get_by(|n| {
        n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("重新啟動並更新")
    })
    .click();
    h.run_steps(3);
    assert!(
        !h.state().allow_close,
        "unsaved document must block restart"
    );
    assert!(matches!(
        h.state().confirm,
        Some(Confirm::Close { exit: true, .. })
    ));

    // Cancel confirmation: staged update is restored and exit is aborted.
    h.get_by(|n| n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("取消"))
        .click();
    h.run_steps(3);
    assert!(!h.state().allow_close);
    assert!(h.state().updates.exit_handoff.is_none());
    assert!(matches!(
        h.state().updates.prepared,
        Some(PreparedUpdate::InPlace(_))
    ));

    // Once documents are clean, restarting sets `allow_close` and populates `update_handoff` on exit.
    h.state_mut().doc_mut().undo();
    assert!(!h.state().doc().is_modified());
    h.state_mut().trigger_update_restart();
    h.run_steps(2);
    assert!(h.state().allow_close);
    eframe::App::on_exit(h.state_mut());
    assert_eq!(
        handoff.lock().unwrap().as_ref(),
        Some(&crate::core::update::ExitHandoff::LegacyApply(apply))
    );
}

/// Update banner opens the Update dialog, and skipping persists `skipped_update`.
#[test]
fn test_update_banner_opens_dialog_and_skip_persists() {
    use crate::core::update::{ApplyKind, InstallTarget};

    let mut h = harness();
    h.state_mut().settings.ui_language = crate::core::settings::UiLanguage::ZhTw;
    h.state_mut().updates.set_test_state(
        sample_update_release(),
        InstallTarget::InPlace {
            kind: ApplyKind::MacApp,
            target: std::path::PathBuf::from("/Applications/MadEdit.app"),
        },
        None,
    );
    h.run_steps(3);

    h.get_by(|n| {
        n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("檢視更新…")
    })
    .click();
    h.run_steps(3);
    assert!(matches!(h.state().dialog, Some(Dialog::Update)));

    h.get_by(|n| {
        n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("略過此版本")
    })
    .click();
    h.run_steps(3);
    assert!(h.state().dialog.is_none());
    assert!(h.state().updates.available.is_none());
    assert_eq!(h.state().settings.skipped_update, "v9.9.9");
}

/// Switching the update channel in Options persists the choice and clears stale update notices.
#[test]
fn test_options_update_channel_persists_and_clears_stale_notice() {
    use crate::core::settings::UpdateChannel;
    use crate::core::update::{ApplyKind, InstallTarget};

    let mut h = harness();
    h.state_mut().settings.ui_language = crate::core::settings::UiLanguage::ZhTw;
    h.state_mut().updates.set_test_state(
        sample_update_release(),
        InstallTarget::InPlace {
            kind: ApplyKind::MacApp,
            target: std::path::PathBuf::from("/Applications/MadEdit.app"),
        },
        None,
    );
    assert_eq!(h.state().settings.update_channel, UpdateChannel::Stable);

    h.state_mut().pending.push(C::Options);
    h.run_steps(4);
    // Hover a row at the top of the page: Windows and Linux have extra graphics rows, which push
    // lower ones out of the scroll area, where the wheel does nothing.
    let scroll_pos = h
        .get_by_role_and_label(egui::accesskit::Role::RadioButton, "淺色")
        .rect()
        .center();
    h.event(Event::PointerMoved(scroll_pos));
    h.event(Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -2000.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(10);
    h.get_by_label("正式版（建議）").click();
    h.run_steps(3);
    h.get_by_label("包含預覽版").click();
    h.run_steps(3);
    h.get_by(|n| n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("確定"))
        .click();
    h.run_steps(3);

    assert_eq!(h.state().settings.update_channel, UpdateChannel::Prerelease);
    assert!(h.state().updates.available.is_none());
}

fn update_target() -> crate::core::update::InstallTarget {
    crate::core::update::InstallTarget::InPlace {
        kind: crate::core::update::ApplyKind::MacApp,
        target: "/Applications/MadEdit.app".into(),
    }
}

/// A prepared update whose staging folder really exists, in a temporary folder.
fn staged_update(
    dir: &std::path::Path,
) -> (std::path::PathBuf, crate::core::update::PreparedUpdate) {
    let root = dir.join("madedit-update-9.9.9-1");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("payload"), "x").unwrap();
    let apply = crate::core::update::InPlaceApply {
        tag: "v9.9.9".into(),
        kind: crate::core::update::ApplyKind::MacApp,
        staged_src: root.join("MadEdit.app"),
        staging_root: root.clone(),
        helper_exe: root.join("MadEdit"),
        install_dst: "/Applications/MadEdit.app".into(),
    };
    (root, crate::core::update::PreparedUpdate::InPlace(apply))
}

/// "Remind me later" hides the banner only; Check for Updates still offers the ready update.
#[test]
fn test_update_reminder_keeps_the_prepared_update_reachable() {
    let tmp = tempfile::tempdir().unwrap();
    let (root, prepared) = staged_update(tmp.path());
    let mut h = harness();
    h.state_mut()
        .updates
        .set_test_state(sample_update_release(), update_target(), Some(prepared));
    h.run_steps(3);
    h.get_by_label("稍後提醒").click();
    h.run_steps(3);
    assert!(h.query_by_label("稍後提醒").is_none(), "banner is hidden");

    let ctx = h.ctx.clone();
    h.state_mut().start_update_check(&ctx, true);
    h.run_steps(3);
    assert!(matches!(h.state().dialog, Some(Dialog::Update)));
    assert!(h.query_by_label("重新啟動並更新").is_some());

    // Quitting without applying deletes the staged files.
    assert!(root.exists());
    eframe::App::on_exit(h.state_mut());
    assert!(!root.exists());
}

/// A check result must not replace a dialog the user is working in.
#[test]
fn test_update_result_waits_for_the_open_dialog() {
    let mut h = harness();
    h.state_mut().pending.push(C::Options);
    h.run_steps(4);
    assert!(matches!(h.state().dialog, Some(Dialog::Options { .. })));
    h.state_mut()
        .updates
        .set_test_check_result(sample_update_release());
    h.run_steps(4);
    assert!(h.state().updates.available.is_some());
    assert!(matches!(h.state().dialog, Some(Dialog::Options { .. })));

    h.get_by(|n| n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("取消"))
        .click();
    h.run_steps(4);
    assert!(matches!(h.state().dialog, Some(Dialog::Update)));
}

/// Changing the channel drops a running check and download along with their results.
#[test]
fn test_update_channel_change_drops_running_work() {
    let tmp = tempfile::tempdir().unwrap();
    let (root, prepared) = staged_update(tmp.path());
    let mut h = harness();
    let updates = &mut h.state_mut().updates;
    updates.set_test_state(
        sample_update_release(),
        update_target(),
        Some(prepared.clone()),
    );
    updates.set_test_check_result(sample_update_release());
    let cancel = updates.set_test_job(prepared);
    updates.clear_for_channel_change();
    assert!(cancel.load(std::sync::atomic::Ordering::Relaxed));
    assert!(!root.exists());
    h.run_steps(4);
    let app = h.state();
    assert!(!app.updates.busy());
    assert!(app.updates.available.is_none() && app.updates.prepared.is_none());
    assert!(app.dialog.is_none());
}

/// No two buttons of the update dialog overlap or leave the window, in any language or state.
#[test]
fn test_update_dialog_buttons_never_overlap() {
    use crate::core::settings::UiLanguage as L;
    use egui::accesskit::Role;
    use egui_kittest::kittest::NodeT as _;
    let tmp = tempfile::tempdir().unwrap();
    let (_, staged) = staged_update(tmp.path());
    let downloaded = crate::core::update::PreparedUpdate::Downloaded {
        tag: "v9.9.9".into(),
        file_path: tmp.path().join("MadEdit.dmg"),
    };
    let mut no_asset = sample_update_release();
    no_asset.asset = None;
    let states = [
        (sample_update_release(), None),
        (no_asset, None),
        (sample_update_release(), Some(staged)),
        (sample_update_release(), Some(downloaded)),
    ];
    for size in [egui::vec2(400.0, 300.0), egui::vec2(1100.0, 720.0)] {
        for language in [
            L::En,
            L::ZhTw,
            L::ZhCn,
            L::Ja,
            L::Ko,
            L::De,
            L::Es,
            L::Fr,
            L::It,
            L::Pt,
        ] {
            let mut h = harness();
            h.set_size(size);
            h.state_mut().settings.ui_language = language;
            for (i, (release, prepared)) in states.iter().enumerate() {
                h.state_mut().updates.set_test_state(
                    release.clone(),
                    update_target(),
                    prepared.clone(),
                );
                h.state_mut().updates.installed_live = None;
                h.state_mut().dialog = Some(Dialog::Update);
                h.run_steps(5);
                let dialog = h.get_by(|n| n.role() == Role::Window);
                let window = dialog.rect();
                let buttons: Vec<(String, egui::Rect)> = dialog
                    .query_all_by(|n| n.role() == Role::Button)
                    .filter_map(|n| Some((n.accesskit_node().label()?, n.rect())))
                    .collect();
                assert!(buttons.len() >= 2, "{language:?} {size:?} {i}: {buttons:?}");
                for (n, (label, rect)) in buttons.iter().enumerate() {
                    // These two sit in the body, which scrolls in a short window.
                    let scrolls = [
                        h.state().t("updates.skip", "略過此版本"),
                        h.state().t("updates.open_browser", "瀏覽器開啟"),
                    ]
                    .contains(&label.as_str());
                    assert!(
                        window.x_range().contains(rect.left())
                            && window.x_range().contains(rect.right())
                            && (scrolls || window.contains_rect(*rect)),
                        "{language:?} {size:?} {i}: {label} {rect:?} leaves {window:?}"
                    );
                    // The body scrolls under the footer, so compare buttons of one row.
                    for (other, r) in &buttons[n + 1..] {
                        let same_row = (rect.center().y - r.center().y).abs() < 4.0;
                        assert!(
                            !same_row || !rect.shrink(0.5).intersects(r.shrink(0.5)),
                            "{language:?} {size:?} {i}: {label} {rect:?} overlaps {other} {r:?}"
                        );
                    }
                }
            }
            // Also verify the live-installed (macOS/Linux post-overwrite) state fits cleanly.
            h.state_mut()
                .updates
                .set_test_state(sample_update_release(), update_target(), None);
            h.state_mut().updates.set_test_live_installed(
                "v9.9.9",
                crate::core::update::ApplyKind::MacApp,
                "/Applications/MadEdit.app".into(),
            );
            h.state_mut().dialog = Some(Dialog::Update);
            h.run_steps(5);
            let dialog = h.get_by(|n| n.role() == Role::Window);
            let window = dialog.rect();
            let buttons: Vec<(String, egui::Rect)> = dialog
                .query_all_by(|n| n.role() == Role::Button)
                .filter_map(|n| Some((n.accesskit_node().label()?, n.rect())))
                .collect();
            assert!(
                buttons.len() >= 2,
                "{language:?} {size:?} live: {buttons:?}"
            );
            for (n, (label, rect)) in buttons.iter().enumerate() {
                assert!(
                    window.contains_rect(*rect),
                    "{language:?} {size:?} live: {label} {rect:?} leaves {window:?}"
                );
                for (other, r) in &buttons[n + 1..] {
                    let same_row = (rect.center().y - r.center().y).abs() < 4.0;
                    assert!(
                        !same_row || !rect.shrink(0.5).intersects(r.shrink(0.5)),
                        "{language:?} {size:?} live: {label} {rect:?} overlaps {other} {r:?}"
                    );
                }
            }
        }
    }
}

/// Polling an external updater's status file transitions MadEdit into the live-installed banner
/// and queues a safe restart handoff when the user clicks "Restart Now".
#[test]
fn test_external_updater_status_transitions_to_live_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let status_file = tmp.path().join("status-1-1.json");
    crate::core::update::write_updater_status(
        &status_file,
        &crate::core::update::UpdaterStatus::Downloading {
            downloaded: 50,
            total: Some(100),
        },
    );

    let mut h = harness();
    h.state_mut()
        .updates
        .set_test_state(sample_update_release(), update_target(), None);
    h.state_mut().updates.set_test_external_updater(
        "v9.9.9",
        crate::core::update::ApplyKind::MacApp,
        "/Applications/MadEdit.app".into(),
        status_file.clone(),
    );
    h.run_steps(3);
    assert!(h.state().updates.busy());

    crate::core::update::write_updater_status(
        &status_file,
        &crate::core::update::UpdaterStatus::Installed {
            tag: "v9.9.9".into(),
        },
    );
    std::thread::sleep(std::time::Duration::from_millis(220));
    h.run_steps(3);
    assert!(h.state().updates.installed_live.is_some());
    assert!(h.query_by_label("立即重新啟動").is_some());

    h.get_by_label("立即重新啟動").click();
    h.run_steps(3);
    assert!(matches!(
        h.state().updates.exit_handoff,
        Some(crate::core::update::ExitHandoff::RestartInstalled { .. })
    ));
}

/// On Windows, clicking "Download & Update" queues a standalone updater exit handoff after
/// confirming unsaved changes, and clears it if the user cancels the save prompt.
#[test]
fn test_windows_update_click_respects_unsaved_cancel_and_queues_handoff() {
    let tmp = tempfile::tempdir().unwrap();
    let win_target = crate::core::update::InstallTarget::InPlace {
        kind: crate::core::update::ApplyKind::WinDir,
        target: tmp.path().join("MadEdit"),
    };
    let mut h = harness();
    h.state_mut().doc_mut().replace_all_text("unsaved");
    h.state_mut()
        .updates
        .set_test_state(sample_update_release(), win_target, None);
    h.state_mut().dialog = Some(Dialog::Update);
    h.run_steps(4);

    h.get_by_label("下載並更新").click();
    h.run_steps(4);
    // Unsaved changes prompt appears while the LaunchUpdater handoff is armed.
    assert!(h.state().confirm.is_some());
    assert!(matches!(
        h.state().updates.exit_handoff,
        Some(crate::core::update::ExitHandoff::LaunchUpdater(_))
    ));

    // Cancelling the unsaved prompt clears the handoff so a later exit will not spawn the updater.
    h.get_by(|n| n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("取消"))
        .click();
    h.run_steps(4);
    assert!(h.state().confirm.is_none());
    assert!(h.state().updates.exit_handoff.is_none());
}

/// Under the "Selected text" scope only the matches completely inside the range are painted:
/// for the user's selection before the first search, for the armed scope after it, and for
/// none without a range. The other scopes highlight the whole document.
#[test]
fn test_find_e2e_scope_highlights_only_matches_in_the_selection() {
    // The number of match-highlight rectangles painted in the last frame.
    fn highlights(h: &Harness<'static, App>) -> usize {
        let color = if App::is_dark(&h.ctx) {
            egui::Color32::from_rgba_unmultiplied(255, 170, 0, 70)
        } else {
            egui::Color32::from_rgba_unmultiplied(255, 190, 0, 110)
        };
        h.output()
            .shapes
            .iter()
            .filter(|s| matches!(&s.shape, egui::Shape::Rect(r) if r.fill == color))
            .count()
    }
    let mut h = harness();
    find_setup(&mut h, "ab ab\nab ab\nab ab", "ab");
    assert_eq!(highlights(&h), 6, "current file: every match");
    h.state_mut().settings.search_scope = SearchScope::Selection;
    h.run_steps(2);
    assert_eq!(highlights(&h), 0, "no selection: nothing to search");
    // From inside the first line's second match to the end of the second line.
    user_select(&mut h, TextPosition::new(0, 4), TextPosition::new(1, 5));
    h.run_steps(2);
    assert_eq!(highlights(&h), 2, "before the first search");
    assert!(h.state_mut().find_next(false));
    h.run_steps(2);
    assert_eq!(
        highlights(&h),
        2,
        "the found match does not narrow the range"
    );
    h.state_mut().settings.search_scope = SearchScope::CurrentFile;
    h.run_steps(2);
    assert_eq!(highlights(&h), 6, "back to the whole document");
}

/// Manual update checks that find no newer version show a clear up-to-date dialog,
/// while automatic background checks stay silent.
#[test]
fn test_manual_update_check_up_to_date_shows_dialog() {
    use egui::accesskit::Role;

    // Background check finding no newer release stays silent.
    let mut h = harness();
    h.state_mut().updates.set_test_check_up_to_date(false);
    h.run_steps(4);
    assert!(h.state().dialog.is_none());

    // Manual check finding no newer release opens the update dialog with the current version.
    h.state_mut().updates.set_test_check_up_to_date(true);
    h.run_steps(4);
    assert!(matches!(h.state().dialog, Some(Dialog::Update)));
    assert_eq!(
        h.state().status.as_ref().map(|(s, _)| s.as_str()),
        Some("目前已是最新版本")
    );
    let dialog = h.get_by(|n| n.role() == Role::Window);
    let window = dialog.rect();
    assert!(dialog.query_by_label("目前已是最新版本").is_some());
    assert!(
        dialog
            .query_by_label(&format!("MadEdit v{}", env!("CARGO_PKG_VERSION")))
            .is_some()
    );
    let ok = dialog.get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some("確定"));
    assert!(window.contains_rect(ok.rect()));
    ok.click();
    h.run_steps(4);
    assert!(h.state().dialog.is_none());

    // If another dialog is open when the manual check completes, wait until it closes.
    h.state_mut().pending.push(C::Options);
    h.run_steps(4);
    assert!(matches!(h.state().dialog, Some(Dialog::Options { .. })));
    h.state_mut().updates.set_test_check_up_to_date(true);
    h.run_steps(4);
    assert!(matches!(h.state().dialog, Some(Dialog::Options { .. })));
    h.get_by(|n| n.role() == Role::Button && n.label().as_deref() == Some("取消"))
        .click();
    h.run_steps(4);
    assert!(matches!(h.state().dialog, Some(Dialog::Update)));
    let dialog = h.get_by(|n| n.role() == Role::Window);
    assert!(dialog.query_by_label("目前已是最新版本").is_some());
}
