//! The erd surface outside a conversation ([`PanelView::read_only_erd`]):
//! nothing edits it, and its owner hears which table was chosen and opened.

use gentle_core::genui::edits::Editable as _;
use gentle_core::genui::erd::{Change, Erd};
use gpui_kit::{
    AppContext as _, Bounds, Context, Entity, IntoElement, Modifiers, ParentElement as _, Pixels,
    Render, ScrollDelta, ScrollEvent, Styled as _, Subscription, TestAppContext, VisualTestContext,
    Window, div, point, px,
};
use serde_json::json;

use super::super::TableEvent;
use super::super::diagram::{DiagramEvent, READABLE_ZOOM};
use super::super::panel::{Body, PanelView};
use super::Seen;
use super::panels::{bounds, click, double_click, drag};

struct Owner {
    view: Entity<PanelView>,
    events: Vec<TableEvent>,
    asked: Vec<Seen>,
    _subscriptions: [Subscription; 2],
}

impl Render for Owner {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.view.clone())
    }
}

fn tables() -> Erd {
    Erd::parse(&json!({"tables": [
        {"id": "users", "columns": [{"name": "id", "type": "int", "pk": true}, "email"]},
        {"id": "orders", "columns": [
            {"name": "id", "type": "int", "pk": true},
            {"name": "user_id", "type": "int", "nullable": true, "fk": "users.id"}
        ]},
        {"id": "logs", "columns": ["at"]}
    ]}))
    .unwrap()
}

/// `erd` with `columns` columns more in `users`.
fn grown(erd: &Erd, columns: usize) -> Erd {
    let mut erd = erd.clone();
    for n in 0..columns {
        erd.apply(&Change::AddColumn {
            table: "users".into(),
            column: gentle_core::genui::erd::Column::new(format!("extra{n}"), None),
        })
        .unwrap();
    }
    erd
}

fn without(erd: &Erd, table: &str) -> Erd {
    let mut erd = erd.clone();
    erd.apply(&Change::RemoveTable {
        table: table.into(),
    })
    .unwrap();
    erd
}

fn open(cx: &mut TestAppContext, erd: Erd) -> (Entity<Owner>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
    });
    let (owner, cx) = cx.add_window_view(|_, cx| {
        let view = cx.new(|cx| PanelView::read_only_erd(erd, cx));
        let subscriptions = [
            cx.subscribe(&view, |owner: &mut Owner, _, event: &TableEvent, _| {
                owner.events.push(event.clone())
            }),
            cx.subscribe(&view, |owner: &mut Owner, _, event: &DiagramEvent, _| {
                owner.asked.push(Seen::from(event))
            }),
        ];
        Owner {
            view,
            events: Vec::new(),
            asked: Vec::new(),
            _subscriptions: subscriptions,
        }
    });
    redraw(cx);
    (owner, cx)
}

/// The first frame measures the canvas, the second fits the tables in it.
fn redraw(cx: &mut VisualTestContext) {
    for _ in 0..2 {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

fn update<R>(
    owner: &Entity<Owner>,
    cx: &mut VisualTestContext,
    change: impl FnOnce(&mut PanelView, &mut Window, &mut Context<PanelView>) -> R,
) -> R {
    let result = cx.update(|window, cx| {
        let view = owner.read(cx).view.clone();
        view.update(cx, |view, cx| change(view, window, cx))
    });
    redraw(cx);
    result
}

/// The tables as drawn, the selection, and the canvas' zoom and bounds.
fn state(
    owner: &Entity<Owner>,
    cx: &mut VisualTestContext,
) -> (Erd, Option<String>, f32, Bounds<Pixels>) {
    cx.update(|_, cx| match &owner.read(cx).view.read(cx).body {
        Some(Body::Erd(s)) => (
            s.edits.working().clone(),
            s.selected.clone(),
            s.canvas.zoom,
            s.canvas.bounds.get(),
        ),
        _ => panic!("not an erd"),
    })
}

fn events(owner: &Entity<Owner>, cx: &mut VisualTestContext) -> Vec<TableEvent> {
    cx.update(|_, cx| owner.update(cx, |owner, _| std::mem::take(&mut owner.events)))
}

fn selected(id: &str) -> TableEvent {
    TableEvent::Selected(id.into())
}

fn opened(id: &str) -> TableEvent {
    TableEvent::Opened(id.into())
}

fn wheel(cx: &mut VisualTestContext, modifiers: Modifiers, y: f32) {
    cx.simulate_event(ScrollEvent {
        position: point(px(300.), px(300.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(y))),
        modifiers,
        ..ScrollEvent::default()
    });
    cx.run_until_parked();
}

fn zoom_by(cx: &mut VisualTestContext, y: f32) {
    let modifiers = cx.update(|_, cx| Modifiers::secondary_key(cx));
    wheel(cx, modifiers, y);
}

#[gpui::test]
fn nothing_edits_it_or_asks_the_agent(cx: &mut TestAppContext) {
    let (owner, cx) = open(cx, tables());
    let screen = cx.update(|window, _| window.viewport_size());
    assert_eq!(
        state(&owner, cx).3.size,
        screen,
        "the canvas is all there is"
    );

    let relation = "genui-erd-relation-orders.user_id->users.id";
    let picks = [
        "genui-erd-table-users",
        "genui-erd-col-orders.user_id",
        relation,
    ];
    for pick in picks {
        click(cx, pick);
        for control in [
            "genui-panel-add",
            "genui-panel-expand",
            "genui-panel-send",
            "genui-pin",
            "genui-export",
            "genui-erd-handle-orders.user_id-l",
            "genui-erd-rename",
            "genui-erd-type",
            "genui-erd-add-column",
            "genui-erd-ask",
            "genui-erd-delete",
            "genui-erd-flag-pk",
            "genui-erd-cardinality-1-n",
        ] {
            assert!(cx.debug_bounds(control).is_none(), "{control} on {pick}");
        }
        cx.simulate_keystrokes("backspace delete");
        double_click(cx, pick);
        cx.simulate_keystrokes("enter");
        cx.simulate_input("renamed");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(state(&owner, cx).0, tables(), "{pick}");
    }
    // Once with a selection to clear, once with nothing left to do.
    cx.simulate_keystrokes("escape escape");
    cx.run_until_parked();
    assert_eq!(state(&owner, cx).1, None);
    assert_eq!(cx.update(|_, cx| owner.read(cx).asked.len()), 0);
}

#[gpui::test]
fn tables_move_and_the_view_pans_and_zooms(cx: &mut TestAppContext) {
    let (owner, cx) = open(cx, tables());
    let name = "genui-erd-table-users";
    let before = bounds(cx, name);
    let from = before.center();
    drag(cx, from, point(from.x + px(120.), from.y + px(80.)));
    let moved = bounds(cx, name);
    assert!(moved.origin.x > before.origin.x + px(60.));
    let table = |erd: &Erd| erd.table("users").map(|t| (t.x, t.y));
    assert_ne!(table(&state(&owner, cx).0), Some((None, None)));

    wheel(cx, Modifiers::none(), -30.);
    assert_eq!(bounds(cx, name).origin.y, moved.origin.y - px(30.));
    let zoom = state(&owner, cx).2;
    zoom_by(cx, -90.);
    assert!(state(&owner, cx).2 < zoom);

    // The move is the only thing there is to undo.
    click(cx, name);
    cx.simulate_keystrokes("secondary-z");
    assert_eq!(state(&owner, cx).0, tables());
}

#[gpui::test]
fn its_owner_hears_the_table_chosen_and_opened(cx: &mut TestAppContext) {
    let (owner, cx) = open(cx, tables());
    click(cx, "genui-erd-table-users");
    assert_eq!(events(&owner, cx), [selected("users")]);
    // The same table still.
    click(cx, "genui-erd-table-users");
    click(cx, "genui-erd-col-users.email");
    assert_eq!(events(&owner, cx), []);
    cx.simulate_keystrokes("enter");
    assert_eq!(events(&owner, cx), [opened("users")]);

    double_click(cx, "genui-erd-table-orders");
    assert_eq!(events(&owner, cx), [selected("orders"), opened("orders")]);
    double_click(cx, "genui-erd-col-users.id");
    assert_eq!(events(&owner, cx), [selected("users"), opened("users")]);

    double_click(cx, "genui-erd-relation-orders.user_id->users.id");
    cx.simulate_keystrokes("enter escape enter");
    assert_eq!(events(&owner, cx), [], "a relation is no table");
}

#[gpui::test]
fn new_tables_keep_what_the_person_arranged(cx: &mut TestAppContext) {
    let (owner, cx) = open(cx, tables());
    let name = "genui-erd-table-users";
    let from = bounds(cx, name).center();
    drag(cx, from, point(from.x + px(120.), from.y + px(80.)));
    zoom_by(cx, -90.);
    let (_, picked, zoom, _) = state(&owner, cx);
    let at = bounds(cx, name).origin;
    assert_eq!(picked.as_deref(), Some("t:users"));

    let next = without(&grown(&tables(), 2), "logs");
    update(&owner, cx, |view, _, cx| view.set_erd(next.clone(), cx));
    let (erd, picked, kept, _) = state(&owner, cx);
    assert_eq!(erd.table("users").unwrap().columns.len(), 4);
    assert!(erd.table("logs").is_none());
    assert_eq!((picked.as_deref(), kept), (Some("t:users"), zoom));
    assert_eq!(bounds(cx, name).origin, at);

    // Its table gone, so is the selection.
    update(&owner, cx, |view, _, cx| {
        view.set_erd(without(&next, "users"), cx)
    });
    assert_eq!(state(&owner, cx).1, None);

    // Another database: the old view says nothing about it.
    let other = Erd::parse(&json!({"tables": [{"id": "parts", "columns": ["id"]}]})).unwrap();
    wheel(cx, Modifiers::none(), -5000.);
    update(&owner, cx, |view, _, cx| view.set_erd(other, cx));
    let shown = bounds(cx, "genui-erd-table-parts");
    let canvas = state(&owner, cx).3;
    assert!((shown.center().x - canvas.center().x).abs() < px(1.));
}

#[gpui::test]
fn a_table_is_found_by_its_id(cx: &mut TestAppContext) {
    let (owner, cx) = open(cx, grown(&tables(), 75));
    for _ in 0..8 {
        zoom_by(cx, -150.);
    }
    assert!(state(&owner, cx).2 < READABLE_ZOOM);

    let show = |owner: &Entity<Owner>, cx: &mut VisualTestContext, id: &str| {
        update(owner, cx, |view, window, cx| {
            view.show_table(id, window, cx)
        })
    };
    assert!(show(&owner, cx, "logs"));
    let (_, picked, zoom, canvas) = state(&owner, cx);
    assert_eq!((picked.as_deref(), zoom), (Some("t:logs"), READABLE_ZOOM));
    let header = bounds(cx, "genui-erd-table-logs");
    assert!((header.center().x - canvas.center().x).abs() < px(2.));
    assert!((header.center().y - canvas.center().y).abs() < px(40.));

    // Taller than the canvas: from its name down.
    assert!(show(&owner, cx, "users"));
    let header = bounds(cx, "genui-erd-table-users");
    assert!((header.center().x - canvas.center().x).abs() < px(2.));
    assert!(header.origin.y >= canvas.origin.y && header.origin.y < canvas.origin.y + px(40.));

    assert!(!show(&owner, cx, "missing"));
    assert_eq!(state(&owner, cx).1.as_deref(), Some("t:users"));
    assert_eq!(events(&owner, cx), [], "its owner asked for it");
}

#[gpui::test]
fn zoomed_out_past_reading_only_the_agents_tables_draw_their_columns(cx: &mut TestAppContext) {
    let column = "genui-erd-col-users.id";
    let far = |cx: &mut VisualTestContext| {
        for _ in 0..8 {
            zoom_by(cx, -150.);
        }
        assert!(cx.debug_bounds("genui-erd-table-users").is_some());
        cx.debug_bounds(column).is_some()
    };
    let (_, own) = open(cx, tables());
    assert!(own.debug_bounds(column).is_some());
    assert!(!far(own));
    let (_, agents) = super::panels::open(cx, "erd", tables().to_value());
    redraw(agents);
    assert!(far(agents));
}
