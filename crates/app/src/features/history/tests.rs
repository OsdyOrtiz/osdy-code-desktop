use std::path::Path;

use gentle_core::git::log::Edge;
use gpui_kit::{
    AppContext as _, Bounds, Entity, Modifiers, Pixels, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, point, px,
};

use super::{HistoryView, Line, avatars::Avatars, git};

fn open<'a>(
    cx: &'a mut TestAppContext,
    cwd: &Path,
    settings: &Path,
    limit: usize,
) -> (Entity<HistoryView>, &'a mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
        cx.set_global(Avatars::offline());
    });
    let mut built = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            let mut view =
                HistoryView::with_settings(cwd.into(), Some(settings.into()), window, cx);
            view.limit = limit;
            view.reload(cx);
            view
        });
        built = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx)
    });
    cx.run_until_parked();
    (built.unwrap(), cx)
}

fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not drawn"))
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let at = bounds(cx, selector).center();
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
}

fn choose(cx: &mut VisualTestContext, keys: &str) {
    click(cx, "history-graph-mode");
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

#[gpui::test]
fn switching_mode_reloads_and_keeps_the_selected_commit_and_page_size(cx: &mut TestAppContext) {
    let Some(repo) = git::branched_repo("history-mode-selection") else {
        return;
    };
    let settings = repo.0.join(".git/test-settings.json");
    let (_, cx) = open(cx, &repo.0, &settings, 4);
    click(cx, "history-subject-m6");
    assert!(cx.debug_bounds("history-selected-m6").is_some());
    assert!(cx.debug_bounds("history-subject-m4").is_none());

    choose(cx, "down down enter");
    assert!(cx.debug_bounds("history-selected-m6").is_some());
    assert!(cx.debug_bounds("history-subject-m5").is_some());
    assert!(cx.debug_bounds("history-earlier").is_some());
    assert!(cx.debug_bounds("history-subject-m4").is_none());
    click(cx, "history-earlier");
    assert!(cx.debug_bounds("history-subject-m4").is_some());
    assert!(cx.debug_bounds("history-subject-f1").is_none());
}

#[gpui::test]
fn mode_picker_remembers_each_repository(cx: &mut TestAppContext) {
    let Some(first) = git::branched_repo("history-mode-first") else {
        return;
    };
    let Some(second) = git::branched_repo("history-mode-second") else {
        return;
    };
    let settings = first.0.join(".git/test-settings.json");
    let (_, first_view) = open(cx, &first.0, &settings, 200);
    assert!(first_view.debug_bounds("history-subject-s1").is_none());
    choose(first_view, "down down down enter");
    assert!(first_view.debug_bounds("history-subject-s1").is_some());

    let (_, second_view) = open(cx, &second.0, &settings, 200);
    assert!(second_view.debug_bounds("history-subject-s1").is_none());
    choose(second_view, "down down enter");
    assert!(
        second_view
            .debug_bounds("history-merge-Merge branch 'side'")
            .is_none()
    );

    let (_, first_again) = open(cx, &first.0, &settings, 200);
    assert!(first_again.debug_bounds("history-subject-s1").is_some());
    let (_, second_again) = open(cx, &second.0, &settings, 200);
    assert!(second_again.debug_bounds("history-subject-s1").is_none());
    assert!(
        second_again
            .debug_bounds("history-merge-Merge branch 'side'")
            .is_none()
    );
}

#[gpui::test]
fn the_expander_toggles_only_its_merge_without_selecting_it(cx: &mut TestAppContext) {
    let Some(repo) = git::branched_repo("history-mode-expander") else {
        return;
    };
    let settings = repo.0.join(".git/test-settings.json");
    let (_, cx) = open(cx, &repo.0, &settings, 200);
    click(cx, "history-subject-m6");
    assert!(cx.debug_bounds("history-subject-s1").is_none());
    assert!(cx.debug_bounds("history-subject-f1").is_none());
    click(cx, "history-merge-Merge branch 'side'");
    assert!(cx.debug_bounds("history-subject-s1").is_some());
    assert!(cx.debug_bounds("history-subject-f1").is_none());
    assert!(cx.debug_bounds("history-selected-m6").is_some());
    click(cx, "history-merge-Merge branch 'side'");
    assert!(cx.debug_bounds("history-subject-s1").is_none());
    assert!(cx.debug_bounds("history-subject-f1").is_none());
    assert!(cx.debug_bounds("history-selected-m6").is_some());
}

#[gpui::test]
fn the_list_pans_to_readable_commit_text_when_junctions_overflow(cx: &mut TestAppContext) {
    let Some(repo) = git::branched_repo("history-mode-overflow") else {
        return;
    };
    let settings = repo.0.join(".git/test-settings.json");
    let (view, cx) = open(cx, &repo.0, &settings, 1);
    let graph = bounds(cx, "history-graph");
    let viewport = view.read_with(cx, |view, _| view.width.get());
    let junctions = (viewport / 8.) as usize + 100;
    view.update(cx, |view, cx| {
        let g = std::rc::Rc::get_mut(&mut view.graph).unwrap();
        g.width = junctions + 1;
        g.rows[0].bottom = (1..=junctions)
            .map(|to| Edge {
                from: 0,
                to,
                color: 0,
            })
            .collect();
        view.lines = std::rc::Rc::new(vec![Line::Commit(0, 0)]);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(bounds(cx, "history-graph").size.width >= px(8. * junctions as f32));
    let before = bounds(cx, "history-subject-m6");
    cx.simulate_event(ScrollEvent {
        position: graph.center(),
        delta: ScrollDelta::Pixels(point(px(-20_000.), px(0.))),
        ..Default::default()
    });
    cx.run_until_parked();
    let after = bounds(cx, "history-subject-m6");
    let pan = view.read_with(cx, |view, _| (view.pan.offset(), view.pan.max_offset()));
    assert!(
        after.origin.x < before.origin.x,
        "viewport {viewport}, before {before:?}, after {after:?}, pan {pan:?}"
    );
    assert!(after.size.width >= px(96.));
    assert!(after.right() <= px(viewport));
}

#[gpui::test]
fn passing_lanes_without_visible_nodes_or_junctions_do_not_widen_the_list(cx: &mut TestAppContext) {
    let Some(repo) = git::branched_repo("history-mode-visible") else {
        return;
    };
    let settings = repo.0.join(".git/test-settings.json");
    let (view, cx) = open(cx, &repo.0, &settings, 1);
    view.update(cx, |view, cx| {
        let g = std::rc::Rc::get_mut(&mut view.graph).unwrap();
        g.width = 181;
        let row = &mut g.rows[0];
        row.lane = 80;
        row.top = (1..=180)
            .map(|from| Edge {
                from,
                to: from,
                color: 0,
            })
            .collect();
        row.bottom = vec![Edge {
            from: 80,
            to: 110,
            color: 0,
        }];
        view.lines = std::rc::Rc::new(vec![Line::Commit(0, 0)]);
        cx.notify();
    });
    cx.run_until_parked();
    let with_junction = bounds(cx, "history-graph").size.width;
    assert!(with_junction <= px(24. + 2. * 14.));
    view.update(cx, |view, cx| {
        std::rc::Rc::get_mut(&mut view.graph).unwrap().rows[0]
            .bottom
            .clear();
        cx.notify();
    });
    cx.run_until_parked();
    assert!(bounds(cx, "history-graph").size.width < with_junction);
}
