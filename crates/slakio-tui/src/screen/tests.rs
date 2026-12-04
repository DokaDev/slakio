use super::*;

const SIZE: Rect = Rect { x: 0, y: 0, width: 120, height: 40 };

fn plain() -> Shape {
    Shape::default()
}

#[test]
fn the_regions_tile_the_screen_above_the_status_line_and_no_row_spans_it() {
    let a = areas(SIZE, plain());
    assert_eq!(a.status, Rect::new(0, 39, 120, 1));
    let list = a.list.unwrap();
    assert_eq!(list, Rect::new(0, 0, 30, 39), "the list from the top left corner");
    assert_eq!((a.work.x, a.work.y, a.work.right()), (list.right(), 0, 120));
    assert_eq!(list_width(200), 36);
    let hidden = areas(SIZE, Shape { list_hidden: true, ..plain() });
    assert_eq!((hidden.list, hidden.work.x, hidden.work.width), (None, 0, 120));
    let tabs = areas(SIZE, Shape { tabs: true, ..plain() });
    assert_eq!((tabs.tabs, tabs.work.y), (Some(Rect::new(30, 0, 90, 1)), 1), "the tab bar: the work area's first row");
}

#[test]
fn the_list_panel_has_the_chip_the_views_a_rule_and_the_rows() {
    let p = list_parts(Rect::new(0, 0, 30, 39), 5);
    assert_eq!(p.title, Rect::new(1, 0, 28, 1), "the top border between the corners");
    assert_eq!(p.views, Rect::new(1, 1, 28, 5), "a row per view");
    assert_eq!(p.rule, Some(6));
    assert_eq!(p.rows, Rect::new(1, 7, 28, 31));
    let folded = list_parts(Rect::new(0, 0, 30, 39), 1);
    assert_eq!((folded.views.height, folded.rule, folded.rows.y), (1, Some(2), 3), "folded: one row");
    let low = list_parts(Rect::new(0, 0, 30, 8), 5);
    assert_eq!((low.views.height, low.rule, low.rows.height), (5, None, 1));
    for nav in [1, 5] {
        for h in 0..10 {
            let p = list_parts(Rect::new(0, 0, 30, h), nav);
            assert!(p.rows.bottom() <= h.saturating_sub(1).max(p.rows.y), "{h}");
        }
    }
}

#[test]
fn a_narrow_screen_gives_the_list_room_to_the_thread_panel() {
    let small = Rect::new(0, 0, 80, 24);
    let a = areas(small, Shape { thread: true, ..plain() });
    assert_eq!(a.list, None, "the list is left out while the thread panel is open");
    let panes = work_panes(a.work, &beside(), None);
    assert!(panes[0].1.width >= MAIN_MIN && panes[1].1.width >= 34);
    let focused = areas(small, Shape { thread: true, list_focused: true, ..plain() });
    assert!(focused.list.is_some(), "a focused list is never left out");
    // Wide enough: the list stays.
    assert!(areas(SIZE, Shape { thread: true, ..plain() }).list.is_some());
    // Too narrow for both panes: the one with the keyboard takes the work area.
    let narrow = Rect::new(0, 0, 60, 20);
    assert_eq!(work_panes(narrow, &beside(), Some(THREAD)), vec![(THREAD, narrow)]);
    assert_eq!(work_panes(narrow, &beside(), Some(MAIN)), vec![(MAIN, narrow)]);
}

#[test]
fn a_pane_has_its_messages_a_divider_and_the_composer() {
    let pane = Rect::new(10, 0, 40, 20);
    let p = pane_parts(pane, 1, None);
    assert_eq!(p.input, Rect::new(11, 18, 38, 1));
    assert_eq!(p.divider, Some(17));
    assert_eq!(p.messages, Rect::new(11, 1, 38, 16));
    assert_eq!(p.also, None);
    assert_eq!(pane_parts(pane, 9, None).input.height, COMPOSER_MAX_LINES);
    let low = pane_parts(Rect::new(0, 0, 40, 4), 1, None);
    assert_eq!(low.divider, None);
    assert_eq!(composer_width(pane), 34);
}

#[test]
fn a_thread_composer_has_the_also_row_under_it_which_goes_first_in_a_low_pane() {
    let pane = Rect::new(10, 0, 40, 20);
    let p = pane_parts(pane, 1, Some(false));
    assert_eq!(p.also, Some(Rect::new(11, 18, 38, 1)), "the last row inside the border");
    assert_eq!(p.input, Rect::new(11, 17, 38, 1), "the composer one row up");
    assert_eq!(p.divider, Some(16));
    assert_eq!(p.messages, Rect::new(11, 1, 38, 15));
    // As low as a composer of two lines just fits: the row goes, the composer stays.
    let low = Rect::new(0, 0, 40, 7);
    let p = pane_parts(low, 2, Some(false));
    assert_eq!((p.also, p.divider, p.input.height), (None, Some(3), 2));
    // One row higher: both.
    let p = pane_parts(Rect { height: 8, ..low }, 2, Some(false));
    assert_eq!((p.also, p.input), (Some(Rect::new(1, 6, 38, 1)), Rect::new(1, 4, 38, 2)));
}

#[test]
fn while_the_reply_goes_to_the_conversation_too_its_row_stays_and_the_composer_gives_up_lines() {
    // Seven rows inside the border: a composer of four lines keeps them all and loses the row
    // while it is off; on, it keeps three lines and the row.
    let low = Rect::new(0, 0, 40, 9);
    let p = pane_parts(low, 4, Some(false));
    assert_eq!((p.also, p.input.height), (None, 4));
    let p = pane_parts(low, 4, Some(true));
    assert_eq!((p.also, p.input, p.divider), (Some(Rect::new(1, 7, 38, 1)), Rect::new(1, 4, 38, 3), Some(3)));
    // Five lines do not fit off (no composer); on, three and the row.
    assert_eq!(pane_parts(low, 5, Some(false)).divider, None);
    let p = pane_parts(low, 5, Some(true));
    assert_eq!((p.input.height, p.also.is_some()), (3, true));
    // Five rows inside: one line and the row. Four: not both, so neither (off, the composer
    // stays alone).
    let p = pane_parts(Rect { height: 7, ..low }, 3, Some(true));
    assert_eq!((p.input.height, p.also.map(|r| r.y)), (1, Some(5)));
    let p = pane_parts(Rect { height: 6, ..low }, 1, Some(true));
    assert_eq!((p.divider, p.input.height, p.also), (None, 0, None));
    assert_eq!(pane_parts(Rect { height: 6, ..low }, 1, Some(false)).input.height, 1);
    // On, whatever the height and the lines: the row wherever the composer is, under it, two
    // rows of messages at least above the divider.
    for height in 0..30 {
        for lines in 1..=6 {
            let p = pane_parts(Rect { height, ..low }, lines, Some(true));
            assert_eq!(p.divider.is_some(), p.also.is_some(), "{height} high, {lines} lines");
            if let (Some(divider), Some(row)) = (p.divider, p.also) {
                assert_eq!((p.input.y, p.input.bottom()), (divider + 1, row.y), "{height} high, {lines} lines");
                assert!(p.messages.height >= 2 && row.bottom() == height - 1, "{height} high, {lines} lines");
            }
        }
    }
}

#[test]
fn the_send_button_ends_the_composers_last_row_and_leaves_its_text_room_or_is_left_out() {
    // A composer of two lines, 38 cells inside the border: its text 34 cells from x 14.
    let input = pane_parts(Rect::new(10, 0, 40, 20), 2, None).input;
    let b = send_button(input, 6).expect("a button");
    assert_eq!(b, Rect::new(42, 18, 6, 1), "the last row, before the blank at the border");
    assert_eq!(b.right() + 1, input.right());
    // The text wraps a blank short of it, while at least 16 cells are left.
    assert_eq!(beside_send(34, 6), Some(27));
    assert_eq!((14 + 27, b.x), (41, 42), "a blank between");
    assert_eq!((beside_send(23, 6), beside_send(22, 6)), (Some(16), None));
    assert_eq!((beside_send(25, 8), beside_send(24, 8)), (Some(16), None));
    // No composer, no button.
    assert_eq!(send_button(pane_parts(Rect::new(0, 0, 40, 4), 1, None).input, 6), None);
}

#[test]
fn the_switcher_sits_under_the_chip_inside_the_screen() {
    assert_eq!(switcher(SIZE, 1, 2), Rect::new(1, 1, SWITCHER_WIDTH, 4));
    assert_eq!(switcher(Rect::new(0, 0, 50, 10), 40, 2).right(), 50, "kept on screen");
    assert_eq!(switcher(Rect::new(0, 0, 20, 10), 0, 30).height, 8);
    // Thirty workspaces, six rows: the list scrolls to keep the cursor in view.
    assert_eq!(switcher_first(0, 6), 0);
    assert_eq!(switcher_first(5, 6), 0);
    assert_eq!(switcher_first(6, 6), 1);
    assert_eq!(switcher_first(29, 6), 24);
}

#[test]
fn small_screens_are_too_small_and_never_panic() {
    assert!(too_small(Rect::new(0, 0, MIN_WIDTH - 1, 40)));
    assert!(too_small(Rect::new(0, 0, 120, MIN_HEIGHT - 1)));
    assert!(!too_small(Rect::new(0, 0, MIN_WIDTH, MIN_HEIGHT)));
    for (w, h) in [(0, 0), (1, 1), (3, 2)] {
        let a = areas(Rect::new(0, 0, w, h), Shape { tabs: true, thread: true, ..plain() });
        let _ = work_panes(a.work, &beside(), Some(THREAD));
        for also in [None, Some(false), Some(true)] {
            let _ = pane_parts(a.work, 3, also);
        }
    }
}

const MAIN: PaneId = PaneId(1);
const THREAD: PaneId = PaneId(2);

/// The conversation with the thread panel beside it.
fn beside() -> Node {
    Node::split(slakio_core::layout::Dir::Row, THREAD_SHARE, Node::Leaf(MAIN), Node::Leaf(THREAD))
}

/// One line in the conversation's composer, `thread_lines` in the thread panel's, with the row
/// under it (off).
fn lines(thread_lines: usize) -> impl Fn(PaneId, usize) -> (usize, Option<bool>) {
    move |id, _| if id == THREAD { (thread_lines, Some(false)) } else { (1, None) }
}

/// The split of the work area as it was worked out before the layout tree, kept to check the
/// tree gives every width the same rectangles.
fn split_before(work: Rect, thread_focused: bool) -> Vec<(PaneId, Rect)> {
    let w = (work.width * 2 / 5).clamp(34, 60);
    if work.width < w + MAIN_MIN {
        return vec![if thread_focused { (THREAD, work) } else { (MAIN, work) }];
    }
    let [main, side] = Layout::horizontal([Constraint::Min(0), Constraint::Length(w)]).areas(work);
    // The panel starts on the main pane's right border: the two share it.
    vec![(MAIN, main), (THREAD, Rect { x: side.x - 1, width: side.width + 1, ..side })]
}

#[test]
fn the_layout_tree_splits_the_work_area_as_before_at_every_width_sharing_the_border() {
    for width in 0..=400 {
        for focused in [MAIN, THREAD] {
            let work = Rect::new(30, 0, width, 40);
            let want = split_before(work, focused == THREAD);
            assert_eq!(work_panes(work, &beside(), Some(focused)), want, "{width} wide");
        }
    }
}

#[test]
fn the_frame_lays_out_each_open_pane_with_its_composer() {
    for (w, h) in [(80, 24), (120, 40), (200, 50)] {
        let size = Rect::new(0, 0, w, h);
        let shape = Shape { thread: true, ..plain() };
        let f = frame(size, shape, Some(&beside()), Some(MAIN), lines(3));
        assert_eq!(f.areas, areas(size, shape), "{w}x{h}");
        let ids: Vec<PaneId> = f.panes.iter().map(|p| p.id).collect();
        assert_eq!(ids, [MAIN, THREAD], "{w}x{h}");
        let m = f.pane(MAIN).unwrap();
        let t = f.pane(THREAD).unwrap();
        assert_eq!(vec![(MAIN, m.rect), (THREAD, t.rect)], work_panes(f.areas.work, &beside(), None), "{w}x{h}");
        assert_eq!(m.parts, pane_parts(m.rect, 1, None), "{w}x{h}");
        assert_eq!(t.parts, pane_parts(t.rect, 3, Some(false)), "{w}x{h}");
        assert!(m.parts.also.is_none() && t.parts.also.is_some(), "{w}x{h}");
        // The panes tile the work area side by side, sharing the border between them.
        assert_eq!((m.rect.x, m.rect.right(), t.rect.right()), (f.areas.work.x, t.rect.x + 1, f.areas.work.right()));
        let inside = Position { x: t.rect.x + 1, y: t.rect.y + 1 };
        assert_eq!(f.pane_at(inside).map(|p| p.id), Some(THREAD));
        assert_eq!(f.pane_at(Position { x: 0, y: h - 1 }), None, "the status line is no pane");
    }
}

#[test]
fn the_frame_shows_no_pane_without_a_conversation_and_one_where_two_do_not_fit() {
    let f = frame(SIZE, plain(), None, None, lines(1));
    assert!(f.panes.is_empty());
    let narrow = Rect::new(0, 0, 60, 20);
    let shape = Shape { thread: true, list_hidden: true, ..plain() };
    for focused in [MAIN, THREAD] {
        let f = frame(narrow, shape, Some(&beside()), Some(focused), lines(2));
        assert_eq!(f.panes.len(), 1);
        assert_eq!((f.panes[0].id, f.panes[0].rect), (focused, f.areas.work));
    }
    let main_only = frame(SIZE, plain(), Some(&Node::Leaf(MAIN)), Some(MAIN), lines(1));
    assert_eq!(main_only.panes.len(), 1);
    assert_eq!(main_only.panes[0].rect, main_only.areas.work);
    // A screen too small to draw still lays out without panicking.
    let _ = frame(Rect::new(0, 0, 3, 2), Shape { thread: true, ..plain() }, Some(&beside()), Some(THREAD), lines(5));
}

#[test]
fn panes_split_either_way_share_each_border_once() {
    use slakio_core::layout::{Dir, Node, Share};
    let half = Share { num: 1, den: 2, min: 1, max: u16::MAX, keep: 1 };
    let (a, b, c) = (PaneId(1), PaneId(2), PaneId(3));
    let tree = Node::split(Dir::Row, half, Node::Leaf(a), Node::split(Dir::Column, half, Node::Leaf(b), Node::Leaf(c)));
    let work = Rect::new(10, 2, 81, 31);
    let got = work_panes(work, &tree, None);
    assert_eq!(
        got,
        vec![(a, Rect::new(10, 2, 41, 31)), (b, Rect::new(50, 2, 41, 16)), (c, Rect::new(50, 17, 41, 16)),]
    );
}

#[test]
fn activity_widens_the_list_but_beside_a_thread_panel() {
    let wide = areas(SIZE, Shape { wide_list: true, ..plain() });
    assert_eq!(wide.list.map(|l| l.width), Some(48), "two fifths of 120");
    assert_eq!(wide_list_width(200), 64);
    assert_eq!(wide_list_width(80), 32);
    assert_eq!(wide_list_width(50), list_width(50), "never narrower than elsewhere");
    let thread = areas(SIZE, Shape { wide_list: true, thread: true, ..plain() });
    assert_eq!(thread.list.map(|l| l.width), Some(30), "a thread panel beside: as elsewhere");
}
