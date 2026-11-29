use std::path::Path;

use gentle_core::git::log::Edge;
use gpui_kit::{
    AppContext as _, Bounds, Entity, InteractiveElement as _, Modifiers, ParentElement as _,
    Pixels, ScrollDelta, ScrollEvent, Styled as _, TestAppContext, VisualTestContext, div, point,
    px, rems,
};

use super::{HistoryView, Line, avatars::Avatars, git};

fn open<'a>(
    cx: &'a mut TestAppContext,
    cwd: &Path,
    settings: &Path,
    limit: usize,
) -> (Entity<HistoryView>, &'a mut VisualTestContext) {
    open_in(cx, cwd, settings, limit, false)
}

fn open_in<'a>(
    cx: &'a mut TestAppContext,
    cwd: &Path,
    settings: &Path,
    limit: usize,
    docked: bool,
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
            if docked {
                view.host = super::Host::Dock(None);
                view.set_dock_visible(true, cx);
            } else {
                view.reload(cx);
            }
            view
        });
        built = Some(view.clone());
        if docked {
            let host = cx.new(|_| HistoryHost(view));
            gpui_kit::base::Root::new(host, window, cx)
        } else {
            gpui_kit::base::Root::new(view, window, cx)
        }
    });
    cx.run_until_parked();
    (built.unwrap(), cx)
}

struct HistoryHost(Entity<HistoryView>);

impl gpui_kit::Render for HistoryHost {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        div().size_full().child(
            div()
                .w(rems(220. / 16.))
                .h(rems(340. / 16.))
                .debug_selector(|| "test-history-allocation".into())
                .child(self.0.clone()),
        )
    }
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

fn open_narrow_dock<'a>(
    cx: &'a mut TestAppContext,
    repo: &Path,
) -> (Entity<HistoryView>, &'a mut VisualTestContext) {
    open_in(cx, repo, &repo.join(".git/test-settings.json"), 200, true)
}

#[gpui::test]
fn docked_history_fills_its_width_and_height_without_overflow(cx: &mut TestAppContext) {
    let repo = git::branched_repo("history-dock-size").expect("Git fixture");
    let (_, cx) = open_narrow_dock(cx, &repo.0);
    let allocation = bounds(cx, "test-history-allocation");
    let body = bounds(cx, "history-body");
    let rows = bounds(cx, "history-rows");
    let footer = bounds(cx, "history-footer");
    assert_eq!(rows.origin.x, allocation.origin.x);
    assert_eq!(rows.size.width, allocation.size.width);
    assert!(rows.origin.y > allocation.origin.y);
    assert!(rows.size.height > px(0.));
    assert!(rows.bottom() <= body.bottom());
    assert_eq!(body.bottom(), footer.origin.y);
    assert_eq!(footer.bottom(), allocation.bottom());
}

#[gpui::test]
fn narrow_dock_keeps_the_commit_subject_visible_in_a_compact_row(cx: &mut TestAppContext) {
    let repo = git::branched_repo("history-dock-compact").expect("Git fixture");
    let (_, cx) = open_narrow_dock(cx, &repo.0);
    let allocation = bounds(cx, "test-history-allocation");
    let subject = bounds(cx, "history-subject-m6");
    assert!(subject.size.width >= px(80.), "{subject:?}");
    assert!(subject.origin.x >= allocation.origin.x && subject.right() <= allocation.right());
    assert_eq!(bounds(cx, "history-graph-content-0").size.height, px(28.));
}

#[gpui::test]
fn one_dock_pan_moves_all_visible_graph_rows_but_not_subjects(cx: &mut TestAppContext) {
    let repo = git::branched_repo("history-dock-pan").expect("Git fixture");
    let (view, cx) = open_narrow_dock(cx, &repo.0);
    view.update(cx, |view, cx| {
        let mut graph = (*view.graph).clone();
        graph.rows[0].lane = 0;
        graph.rows[0].bottom = (1..=24)
            .map(|to| Edge {
                from: 0,
                to,
                color: to,
            })
            .collect();
        graph.rows[1].lane = 24;
        graph.width = 25;
        view.set_graph(graph);
        view.lines = std::rc::Rc::new(vec![Line::Commit(0, 0), Line::Commit(1, 1)]);
        cx.notify();
    });
    cx.run_until_parked();
    let first = bounds(cx, "history-graph-content-0");
    let second = bounds(cx, "history-graph-content-24");
    assert_eq!(first.origin.x, second.origin.x);
    let subject = bounds(cx, "history-subject-m6");
    click(cx, "history-pan-right");
    let shift = bounds(cx, "history-graph-content-0").origin.x - first.origin.x;
    assert!(shift < px(0.));
    assert_eq!(
        bounds(cx, "history-graph-content-24").origin.x - second.origin.x,
        shift
    );
    assert_eq!(bounds(cx, "history-subject-m6"), subject);
    click(cx, "history-pan-left");
    assert_eq!(bounds(cx, "history-graph-content-0"), first);
    assert_eq!(bounds(cx, "history-graph-content-24"), second);
}

#[gpui::test]
fn full_pane_retains_its_row_height_and_subject_width(cx: &mut TestAppContext) {
    let repo = git::branched_repo("history-full-layout").expect("Git fixture");
    let (_, cx) = open(cx, &repo.0, &repo.0.join(".git/test-settings.json"), 200);
    assert_eq!(bounds(cx, "history-graph").size.height, px(30.));
    assert!(bounds(cx, "history-subject-m6").size.width >= px(96.));
    assert!(cx.debug_bounds("history-pan-right").is_none());
}
