use bratan_client::tooltip::layout;
use bratan_proto::model::Rect;
use unicode_width::UnicodeWidthStr;

#[test]
fn last_row_flips_up_and_keeps_all_setting_descriptions_readable() {
    for scale in [1, 2] {
        let (w, h) = (360 * scale, 240 * scale);
        let (cw, ch) = (8 * scale, 16 * scale);
        let anchor = Rect {
            x: w - 2 * cw,
            y: h - 2 * ch,
            w: 2 * cw,
            h: ch,
        };
        for setting in bratan_config::settings::all() {
            let tip = layout(setting.description, anchor, (w, h), (cw, ch)).unwrap();
            let r = tip.rect;
            assert!(r.y > 0 && r.y + r.h < anchor.y);
            assert!(r.x > 0 && r.x + r.w < w);
            assert_eq!(tip.lines.join(" "), setting.description, "{}", setting.key);
            assert_eq!(r.h, tip.lines.len() as i32 * ch + 2 * tip.padding.1);
            for line in tip.lines {
                assert!(line.width() as i32 * cw + 2 * tip.padding.0 <= r.w);
            }
        }
    }
}

#[test]
fn long_paths_wrap_by_cells_and_explicit_lines_are_kept() {
    let anchor = Rect {
        x: 0,
        y: 0,
        w: 16,
        h: 24,
    };
    let text = "⚠ invalid value\n資料/設定/資料/設定/資料/設定.conf\nChoose a theme.";
    let tip = layout(text, anchor, (160, 240), (8, 16)).unwrap();
    assert!(tip.rect.x > 0 && tip.rect.y > anchor.h);
    assert_eq!(tip.lines[0], "⚠ invalid value");
    assert_eq!(tip.lines.last().unwrap(), "Choose a theme.");
    assert_eq!(tip.lines.concat(), text.replace('\n', ""));
    assert!(tip.lines.iter().all(|s| s.width() <= 17));
}

#[test]
fn variation_selectors_and_joined_emoji_fit_the_rendered_cell_grid() {
    use unicode_width::UnicodeWidthChar;
    let anchor = Rect {
        x: 0,
        y: 0,
        w: 24,
        h: 24,
    };
    let tip = layout("abcd⚠️👩‍💻", anchor, (58, 160), (8, 16)).unwrap();
    assert!(tip.rect.x + tip.rect.w < 58);
    for line in tip.lines {
        let cells: usize = line.chars().filter_map(UnicodeWidthChar::width).sum();
        assert!(cells as i32 * 8 + 2 * tip.padding.0 <= tip.rect.w);
    }
}

#[test]
fn a_tiny_window_limits_the_text_and_border() {
    let anchor = Rect {
        x: 68,
        y: 16,
        w: 12,
        h: 16,
    };
    let text = "A very long warning that cannot possibly fit in the available height";
    let tip = layout(text, anchor, (80, 44), (8, 16)).unwrap();
    assert_eq!(tip.lines.len(), 2);
    assert!(tip.lines.last().unwrap().ends_with('…'));
    let r = tip.rect;
    assert!(r.x >= 1 && r.y >= 1 && r.x + r.w < 80 && r.y + r.h < 44);
    assert!(layout(text, anchor, (25, 15), (8, 16)).is_none());
    assert!(layout(text, anchor, (0, 0), (8, 16)).is_none());
}
