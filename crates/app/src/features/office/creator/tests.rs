use std::{cell::RefCell, path::PathBuf, rc::Rc};

use gentle_core::office::{
    Face, Frames, Hair, Look, Top,
    world::{CLOTH, CastMember, Characters, HAIR, Lineup, MAX_NAME, Role, SKIN},
};
use gpui::TestAppContext;
// Not `super::*`: it would bring GPUI's own `test` attribute.
use gpui_kit::{
    AppContext as _, Bounds, Entity, Modifiers, Point, ScrollDelta, ScrollEvent, VisualTestContext,
    WindowBounds, WindowOptions, point, px, size,
};

use super::super::Cast;
use super::{
    CharacterCreator, CreatorEvent, FACES, FRAMES, HAIRS, TOPS, load, make_woman, random_look,
};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "osdy-office-creator-{}-{:x}",
            std::process::id(),
            getrandom::u64().unwrap()
        ));
        std::fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn file(&self) -> PathBuf {
        // The data folder may not exist yet.
        self.0.join("data").join("office-characters.json")
    }

    fn write(&self, text: &str) {
        std::fs::create_dir_all(self.file().parent().unwrap()).unwrap();
        std::fs::write(self.file(), text).unwrap();
    }

    fn files(&self) -> Vec<String> {
        std::fs::read_dir(self.0.join("data"))
            .map(|entries| {
                entries
                    .map(|e| e.unwrap().file_name().into_string().unwrap())
                    .collect()
            })
            .unwrap_or_default()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The characters and lineup of a save.
type Saved = (Option<Characters>, Option<Lineup>);
type Events = Rc<RefCell<Vec<Option<Saved>>>>;

const WORKER: CastMember = CastMember::Role(Role::Worker);
/// Who every session starts with.
const TEAM: [CastMember; 5] = [
    CastMember::Role(Role::Explorer),
    WORKER,
    CastMember::Role(Role::Verifier),
    CastMember::Role(Role::Reviewer),
    CastMember::Role(Role::Other),
];

const SESSION: &str = "one";

fn lineup(boss: usize, teammates: [CastMember; 5]) -> Lineup {
    let boss = CastMember::Boss(boss);
    Lineup { boss, teammates }
}

/// Another window's choice for the session.
fn chosen_elsewhere(lineup: Lineup, cx: &mut VisualTestContext) {
    TestAppContext::update(cx, |cx| {
        cx.set_global(Cast {
            characters: Characters::default(),
            lineups: [(SESSION.to_owned(), lineup)].into(),
        })
    });
}

/// A creator in its own window and what it emits: `None` is a cancel. The
/// session has the original teammates and `boss`.
fn open(
    scratch: &Scratch,
    member: CastMember,
    boss: usize,
    width: f32,
    cx: &mut TestAppContext,
) -> (Entity<CharacterCreator>, Events, VisualTestContext) {
    let events = Events::default();
    let path = Some(scratch.file());
    let (handle, view) = cx.update(|cx| {
        if !cx.has_global::<crate::shared::themes::Themes>() {
            gpui_kit::init(cx);
            crate::shared::themes::init(cx);
        }
        cx.set_reduce_motion(true);
        let mut view = None;
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                Point::default(),
                size(px(width), px(1400.)),
            ))),
            ..Default::default()
        };
        let (handle, _) = gpui_kit::open_window(options, cx, |window, cx| {
            let creator = cx.new(|cx| {
                CharacterCreator::new(path, member, SESSION.into(), lineup(boss, TEAM), window, cx)
            });
            view = Some(creator.clone());
            cx.new(|cx| gpui_kit::base::Root::new(creator, window, cx))
        })
        .unwrap();
        let view = view.unwrap();
        let log = events.clone();
        cx.subscribe(&view, move |_, event, _| {
            log.borrow_mut().push(match event {
                CreatorEvent::Saved { characters, lineup } => {
                    Some((characters.as_deref().cloned(), *lineup))
                }
                CreatorEvent::Cancelled => None,
            });
        })
        .detach();
        (handle, view)
    });
    let cx = VisualTestContext::from_window(handle, cx);
    cx.run_until_parked();
    (view, events, cx)
}

fn click(selector: &'static str, cx: &mut VisualTestContext) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is on screen"));
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

#[gpui::test]
fn office_creator_saves_every_part_of_a_teammate_for_all_sessions(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let (_, events, mut cx) = open(&scratch, WORKER, 1, 1400., cx);
    click("creator-name", &mut cx);
    cx.simulate_input("s ");
    for choice in [
        "creator-woman",
        "creator-skin-5",
        "creator-hair-5",
        "creator-hair-color-7",
        "creator-face-3",
        "creator-top-3",
        "creator-top-color-0",
        "creator-legs-color-1",
        "creator-detail-color-2",
        "creator-accessory-0",
        "creator-accessory-1",
        "creator-accessory-2",
        "creator-save",
    ] {
        click(choice, &mut cx);
    }
    let mut expected = Characters::default();
    *expected.name_mut(WORKER) = "Udaldos".into();
    *expected.look_mut(WORKER) = Look {
        woman: true,
        skin: SKIN[5],
        hair: Hair::Bun,
        hair_color: HAIR[7],
        face: Face::Freckles,
        top: Top::Suit,
        top_color: CLOTH[0],
        legs_color: CLOTH[1],
        detail_color: CLOTH[2],
        // This teammate already wore them.
        glasses: false,
        headphones: true,
        cap: true,
        frames: Frames::Dark,
    };
    assert_eq!(*events.borrow(), [Some((Some(expected.clone()), None))]);
    assert_eq!(load(Some(&scratch.file())), expected);
    assert_eq!(scratch.files(), ["office-characters.json"]);
}

#[gpui::test]
fn office_creator_offers_the_new_hair_clothes_and_glasses(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    // The ninth boss of an earlier version, now a teammate.
    let (_, _, mut cx) = open(&scratch, CastMember::Boss(8), 0, 1400., cx);
    for choice in [
        "creator-hair-11",
        "creator-face-5",
        "creator-top-11",
        "creator-detail-color-0",
    ] {
        click(choice, &mut cx);
    }
    // The last options are below the edge: scroll to them.
    let options = cx.debug_bounds("creator-detail-color-0").unwrap().center();
    cx.simulate_event(ScrollEvent {
        position: options,
        delta: ScrollDelta::Pixels(point(px(0.), px(-2000.))),
        ..Default::default()
    });
    cx.run_until_parked();
    let (frames, save) = (
        cx.debug_bounds("creator-frames-3").unwrap(),
        cx.debug_bounds("creator-save").unwrap(),
    );
    assert!(frames.bottom() <= save.top(), "{frames:?} {save:?}");
    click("creator-frames-3", &mut cx);
    click("creator-save", &mut cx);
    let saved = load(Some(&scratch.file()));
    assert_eq!(
        *saved.look(CastMember::Boss(8)),
        Look {
            hair: Hair::LongCurls,
            face: Face::Grin,
            top: Top::Sleeveless,
            detail_color: CLOTH[0],
            frames: Frames::Red,
            ..Characters::default().bosses[8]
        }
    );
    // Without glasses there are no frames to choose.
    click("creator-accessory-0", &mut cx);
    assert!(cx.debug_bounds("creator-frames-3").is_none());
}

/// Every original character can be put together again in the creator.
#[test]
fn office_creator_has_every_part_the_original_characters_wear() {
    let cast = Characters::default();
    for look in cast.members().map(|member| cast.look(member)) {
        assert!(HAIRS.iter().any(|(hair, _)| *hair == look.hair));
        assert!(FACES.iter().any(|(face, _)| *face == look.face));
        assert!(TOPS.iter().any(|(top, _)| *top == look.top));
        assert!(FRAMES.iter().any(|(frames, _)| *frames == look.frames));
    }
}

#[gpui::test]
fn office_creator_chooses_and_edits_another_boss(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let (view, events, mut cx) = open(&scratch, CastMember::Boss(0), 0, 1400., cx);
    assert!(cx.debug_bounds("creator-use-boss").is_none());
    // Looking at another boss doesn't give it the session.
    click("creator-boss-4", &mut cx);
    assert_eq!(view.read_with(&cx, |v, _| v.lineup), lineup(0, TEAM));
    click("creator-use-boss", &mut cx);
    click("creator-save", &mut cx);
    assert_eq!(*events.borrow(), [Some((None, Some(lineup(4, TEAM))))]);
    assert!(!scratch.file().exists(), "no character changed");

    click("creator-man", &mut cx);
    click("creator-accessory-2", &mut cx);
    click("creator-save", &mut cx);
    let saved = load(Some(&scratch.file()));
    assert!(saved.bosses[4].cap);
    let edited = Some((Some(saved), None));
    assert_eq!(events.borrow()[1], edited);
}

#[gpui::test]
fn office_creator_assigns_former_bosses_without_rewriting_older_looks(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let legacy = r#"{
        "version": 1, "roles": {},
        "bosses": {"7": {"name": "Mara", "look": {
            "woman": true, "skin": [246, 199, 155], "hair": "ponytail",
            "hair_color": [224, 168, 64], "face": "smile", "top": "suit",
            "top_color": [60, 140, 108], "legs_color": [40, 84, 68],
            "detail_color": [240, 208, 112], "glasses": true,
            "headphones": false, "cap": false
        }}}
    }"#;
    scratch.write(legacy);
    let old = CastMember::Boss(7);
    let (_, events, mut cx) = open(&scratch, old, 0, 1400., cx);
    // Both were bosses when the file was saved.
    click("creator-replace-0", &mut cx);
    click("creator-boss-8", &mut cx);
    click("creator-replace-4", &mut cx);
    click("creator-save", &mut cx);
    let mut team = TEAM;
    (team[0], team[4]) = (old, CastMember::Boss(8));
    assert_eq!(*events.borrow(), [Some((None, Some(lineup(0, team))))]);
    assert_eq!(std::fs::read(scratch.file()).unwrap(), legacy.as_bytes());
    let saved = load(Some(&scratch.file()));
    assert_eq!(saved.name(old), "Mara");
    assert!(saved.look(old).glasses);
    assert_eq!(saved.look(old).frames, Frames::Dark);

    // Editing one as a teammate keeps the other as it was saved.
    click("creator-accessory-2", &mut cx);
    click("creator-save", &mut cx);
    let mut expected = saved;
    expected.look_mut(CastMember::Boss(8)).cap = true;
    assert_eq!(load(Some(&scratch.file())), expected);
    let edited = Some((Some(expected), None));
    assert_eq!(events.borrow()[1], edited);
}

#[gpui::test]
fn office_creator_keeps_another_windows_characters_when_saving(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let (_, _, mut first) = open(&scratch, WORKER, 0, 1400., cx);
    let (_, events, mut second) = open(&scratch, CastMember::Boss(2), 0, 1400., cx);
    click("creator-accessory-2", &mut first);
    click("creator-save", &mut first);
    click("creator-accessory-1", &mut second);
    click("creator-save", &mut second);
    let saved = load(Some(&scratch.file()));
    assert!(saved.look(WORKER).cap);
    assert!(saved.bosses[2].headphones);
    assert_eq!(*events.borrow(), [Some((Some(saved), None))]);
}

#[gpui::test]
fn office_creator_never_replaces_a_file_it_cannot_read(cx: &mut TestAppContext) {
    for text in ["{ not json", r#"{"version":2,"bosses":{},"roles":{}}"#] {
        let scratch = Scratch::new();
        scratch.write(text);
        assert_eq!(load(Some(&scratch.file())), Characters::default());
        let (_, events, mut cx) = open(&scratch, WORKER, 0, 1400., cx);
        assert!(cx.debug_bounds("creator-error").is_some());
        click("creator-accessory-2", &mut cx);
        click("creator-save", &mut cx);
        assert!(cx.debug_bounds("creator-error").is_some());
        assert!(events.borrow().is_empty());
        assert_eq!(std::fs::read_to_string(scratch.file()).unwrap(), text);
        assert_eq!(scratch.files(), ["office-characters.json"]);
    }
}

#[gpui::test]
fn office_creator_asks_for_a_name_and_cancel_saves_nothing(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let (view, events, mut cx) = open(&scratch, WORKER, 0, 1400., cx);
    click("creator-name", &mut cx);
    cx.simulate_input(&"x".repeat(MAX_NAME));
    click("creator-role-0", &mut cx);
    click("creator-save", &mut cx);
    assert!(cx.debug_bounds("creator-error").is_some());
    // Back on the one whose name is too long.
    assert!(view.read_with(&cx, |v, _| v.member) == WORKER);
    assert!(events.borrow().is_empty());
    click("creator-cancel", &mut cx);
    assert_eq!(*events.borrow(), [None]);
    assert!(!scratch.file().exists());
}

/// Whoever the file has as a boss or a role.
#[gpui::test]
fn office_creator_lists_who_is_in_the_session_before_the_others(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let (view, _, mut cx) = open(&scratch, WORKER, 4, 1400., cx);
    let listed = |rows: &[&'static str], cx: &mut VisualTestContext| {
        let tops: Vec<_> = (rows.iter())
            .map(|row| cx.debug_bounds(row).unwrap().top())
            .collect();
        assert!(tops.is_sorted(), "{rows:?}: {tops:?}");
        assert!(tops[5] + px(60.) < tops[6], "no gap: {tops:?}");
    };
    listed(
        &[
            "creator-boss-4",
            "creator-role-0",
            "creator-role-1",
            "creator-role-2",
            "creator-role-3",
            "creator-role-4",
            "creator-boss-0",
        ],
        &mut cx,
    );
    // A teammate made boss, and someone from outside for another.
    click("creator-use-boss", &mut cx);
    click("creator-boss-8", &mut cx);
    click("creator-replace-2", &mut cx);
    listed(
        &[
            "creator-role-1",
            "creator-role-0",
            "creator-boss-4",
            "creator-boss-8",
            "creator-role-3",
            "creator-role-4",
            "creator-role-2",
        ],
        &mut cx,
    );
    // Everyone is in one place, and the list says which.
    let captions = view.read_with(&cx, |v, _| {
        let characters = Characters::default();
        let named = |m| format!("{}: {}", characters.name(m), v.caption(m));
        let mut captions: Vec<_> = characters.members().map(named).collect();
        captions.sort();
        captions
    });
    assert_eq!(
        captions,
        [
            "Ada: Not in this session",
            "Daniela: Not in this session",
            "Edgardo: Teammate 3",
            "Fabiola: Teammate 5",
            "Gabriel: Teammate 4",
            "Jeanine: Not in this session",
            "Juan: Not in this session",
            "Lisha: Not in this session",
            "Mario: Not in this session",
            "Maryury: Teammate 1",
            "Nohelia: Not in this session",
            "Osdy: Not in this session",
            "Romario: Teammate 2",
            "Udaldo: This session's boss",
        ]
    );
}

#[gpui::test]
fn office_creator_swaps_places_and_replaces_with_anyone(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let (view, events, mut cx) = open(&scratch, WORKER, 0, 1400., cx);
    let now = |cx: &VisualTestContext| view.read_with(cx, |v, _| v.lineup);
    let [a, b, c, d, e] = TEAM;
    let osdy = CastMember::Boss(0);
    // Nobody swaps with themselves.
    assert!(cx.debug_bounds("creator-replace-1").is_none());
    // A teammate made boss leaves their place to the one before.
    click("creator-use-boss", &mut cx);
    let promoted = Lineup {
        boss: b,
        teammates: [a, osdy, c, d, e],
    };
    assert_eq!(now(&cx), promoted);
    assert!(cx.debug_bounds("creator-use-boss").is_none());
    // The boss swaps with a teammate too.
    click("creator-replace-4", &mut cx);
    let teammates = [a, osdy, c, d, b];
    assert_eq!(now(&cx), Lineup { boss: e, teammates });
    // Two teammates swap.
    click("creator-role-0", &mut cx);
    assert_eq!(now(&cx).boss, e, "looking changes nothing");
    click("creator-replace-3", &mut cx);
    let teammates = [d, osdy, c, a, b];
    assert_eq!(now(&cx), Lineup { boss: e, teammates });
    // Someone from outside takes the place of a teammate, or of the boss.
    click("creator-boss-4", &mut cx);
    click("creator-replace-1", &mut cx);
    click("creator-boss-3", &mut cx);
    click("creator-use-boss", &mut cx);
    let expected = lineup(3, [d, CastMember::Boss(4), c, a, b]);
    assert_eq!(now(&cx), expected);
    click("creator-save", &mut cx);
    assert_eq!(*events.borrow(), [Some((None, Some(expected)))]);
    assert!(!scratch.file().exists(), "no character changed");
}

#[gpui::test]
fn office_creator_joins_its_choice_with_another_windows(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let (_, events, mut cx) = open(&scratch, CastMember::Boss(3), 0, 1400., cx);
    click("creator-replace-0", &mut cx);
    let mut team = TEAM;
    team[4] = CastMember::Boss(6);
    chosen_elsewhere(lineup(5, team), &mut cx);
    click("creator-save", &mut cx);
    team[0] = CastMember::Boss(3);
    assert_eq!(*events.borrow(), [Some((None, Some(lineup(5, team))))]);
}

/// Neither the same place nor the same person twice.
#[gpui::test]
fn office_creator_saves_nothing_over_another_windows_choice(cx: &mut TestAppContext) {
    let mut same_place = TEAM;
    same_place[0] = CastMember::Boss(6);
    let mut same_person = TEAM;
    same_person[2] = CastMember::Boss(3);
    for other in [same_place, same_person].map(|team| lineup(0, team)) {
        let scratch = Scratch::new();
        let (view, events, mut cx) = open(&scratch, CastMember::Boss(3), 0, 1400., cx);
        click("creator-accessory-2", &mut cx);
        click("creator-replace-0", &mut cx);
        chosen_elsewhere(other, &mut cx);
        click("creator-save", &mut cx);
        assert!(events.borrow().is_empty());
        assert!(!scratch.file().exists());
        assert!(cx.debug_bounds("creator-error").is_some());
        // The other window's choice is shown and the look edited here kept.
        view.read_with(&cx, |v, _| {
            assert_eq!(v.lineup, other);
            assert!(v.cast.look(CastMember::Boss(3)).cap);
        });
        click("creator-save", &mut cx);
        let saved = load(Some(&scratch.file()));
        assert!(saved.look(CastMember::Boss(3)).cap);
        assert_eq!(*events.borrow(), [Some((Some(saved), None))]);
        TestAppContext::update(&cx, |cx| {
            cx.remove_global::<Cast>();
        });
    }
}

#[gpui::test]
fn office_creator_offers_every_place_in_a_narrow_pane(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let (view, _, mut cx) = open(&scratch, CastMember::Boss(3), 0, 400., cx);
    assert!(view.read_with(&cx, |v, _| v.narrow));
    for place in [
        "creator-replace-0",
        "creator-replace-1",
        "creator-replace-2",
        "creator-replace-3",
        "creator-replace-4",
    ] {
        let bounds = cx.debug_bounds(place).unwrap();
        assert!(
            bounds.left() >= px(0.) && bounds.right() <= px(400.),
            "{place}"
        );
    }
}

#[gpui::test]
fn office_creator_stacks_in_a_narrow_pane(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let (view, _, mut wide) = open(&scratch, WORKER, 0, 1400., cx);
    assert!(!view.read_with(&wide, |v, _| v.narrow));
    let (cast, name) = (
        wide.debug_bounds("creator-boss-0").unwrap(),
        wide.debug_bounds("creator-name").unwrap(),
    );
    assert!(name.left() > cast.right());
    let (view, _, mut narrow) = open(&scratch, WORKER, 0, 700., cx);
    assert!(view.read_with(&narrow, |v, _| v.narrow));
    let (cast, name) = (
        narrow.debug_bounds("creator-boss-0").unwrap(),
        narrow.debug_bounds("creator-name").unwrap(),
    );
    assert!(name.top() > cast.bottom());
}

#[test]
fn office_creator_never_gives_a_woman_a_beard_by_itself() {
    let beard = FACES.iter().position(|(f, _)| *f == Face::Beard).unwrap() as u8;
    let mut dice = [0; 16];
    dice[3] = beard;
    let woman = random_look(dice);
    assert!(woman.woman && woman.face == Face::Calm);
    dice[8] = 1;
    let man = random_look(dice);
    assert!(!man.woman && man.face == Face::Beard);
    let mut trimmed = Look {
        face: Face::Stubble,
        ..man
    };
    make_woman(&mut trimmed);
    assert!(trimmed.woman && trimmed.face == Face::Calm);
    // Any die is a valid choice.
    random_look([u8::MAX; 16]);
}
