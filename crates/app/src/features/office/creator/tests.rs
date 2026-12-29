use std::{cell::RefCell, path::PathBuf, rc::Rc};

use gentle_core::office::{
    Face, Frames, Hair, Look, Top,
    world::{CLOTH, CastMember, Characters, HAIR, MAX_NAME, Role, SKIN},
};
use gpui::TestAppContext;
// Not `super::*`: it would bring GPUI's own `test` attribute.
use gpui_kit::{
    AppContext as _, Bounds, Entity, Modifiers, Point, VisualTestContext, WindowBounds,
    WindowOptions, px, size,
};

use super::{
    CharacterCreator, CreatorEvent, FACES, FRAMES, HAIRS, TOPS, load, make_woman, random_look,
    teammate_label,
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

type Events = Rc<RefCell<Vec<Option<(Option<Characters>, Option<usize>)>>>>;

const WORKER: CastMember = CastMember::Role(Role::Worker);

/// A creator in its own window and what it emits: `None` is a cancel.
fn open(
    scratch: &Scratch,
    member: CastMember,
    boss: Option<usize>,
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
            let creator = cx.new(|cx| CharacterCreator::new(path, member, boss, window, cx));
            view = Some(creator.clone());
            cx.new(|cx| gpui_kit::base::Root::new(creator, window, cx))
        })
        .unwrap();
        let view = view.unwrap();
        let log = events.clone();
        cx.subscribe(&view, move |_, event, _| {
            log.borrow_mut().push(match event {
                CreatorEvent::Saved { characters, boss } => {
                    Some((characters.as_deref().cloned(), *boss))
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
    let (_, events, mut cx) = open(&scratch, WORKER, Some(1), 1400., cx);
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
    assert_eq!(*events.borrow(), [Some((Some(expected.clone()), Some(1)))]);
    assert_eq!(load(Some(&scratch.file())), expected);
    assert_eq!(scratch.files(), ["office-characters.json"]);
}

#[gpui::test]
fn office_creator_offers_the_new_hair_clothes_and_glasses(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    // A ninth boss, after the eight there were.
    let (_, _, mut cx) = open(&scratch, CastMember::Boss(8), None, 1400., cx);
    for choice in [
        "creator-hair-11",
        "creator-face-5",
        "creator-top-11",
        "creator-detail-color-0",
        "creator-frames-3",
        "creator-save",
    ] {
        click(choice, &mut cx);
    }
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

/// Not by role: anyone can do any subagent's work.
#[test]
fn office_creator_numbers_the_five_teammates() {
    assert_eq!(
        Role::ALL.map(teammate_label),
        [
            "Teammate 1",
            "Teammate 2",
            "Teammate 3",
            "Teammate 4",
            "Teammate 5"
        ]
    );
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
    let (view, events, mut cx) = open(&scratch, CastMember::Boss(0), Some(0), 1400., cx);
    assert!(cx.debug_bounds("creator-use-boss").is_none());
    // Looking at another boss doesn't give it the session.
    click("creator-boss-4", &mut cx);
    assert_eq!(view.read_with(&cx, |v, _| v.boss), Some(0));
    click("creator-use-boss", &mut cx);
    click("creator-save", &mut cx);
    assert_eq!(*events.borrow(), [Some((None, Some(4)))]);
    assert!(!scratch.file().exists(), "no character changed");

    click("creator-man", &mut cx);
    click("creator-accessory-2", &mut cx);
    click("creator-save", &mut cx);
    let saved = load(Some(&scratch.file()));
    assert!(saved.bosses[4].cap);
    assert_eq!(events.borrow()[1], Some((Some(saved), Some(4))));
}

#[gpui::test]
fn office_creator_assigns_the_ninth_boss_without_rewriting_older_looks(cx: &mut TestAppContext) {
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
    let (_, events, mut cx) = open(&scratch, old, Some(7), 1400., cx);
    click("creator-boss-8", &mut cx);
    click("creator-use-boss", &mut cx);
    click("creator-save", &mut cx);
    assert_eq!(*events.borrow(), [Some((None, Some(8)))]);
    assert_eq!(std::fs::read(scratch.file()).unwrap(), legacy.as_bytes());
    let saved = load(Some(&scratch.file()));
    assert_eq!(saved.name(old), "Mara");
    assert!(saved.look(old).glasses);
    assert_eq!(saved.look(old).frames, Frames::Dark);
}

#[gpui::test]
fn office_creator_keeps_another_windows_characters_when_saving(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let (_, _, mut first) = open(&scratch, WORKER, None, 1400., cx);
    let (_, events, mut second) = open(&scratch, CastMember::Boss(2), None, 1400., cx);
    assert!(second.debug_bounds("creator-use-boss").is_none());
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
        let (_, events, mut cx) = open(&scratch, WORKER, None, 1400., cx);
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
    let (view, events, mut cx) = open(&scratch, WORKER, None, 1400., cx);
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

#[gpui::test]
fn office_creator_stacks_in_a_narrow_pane(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let (view, _, mut wide) = open(&scratch, WORKER, None, 1400., cx);
    assert!(!view.read_with(&wide, |v, _| v.narrow));
    let (cast, name) = (
        wide.debug_bounds("creator-boss-0").unwrap(),
        wide.debug_bounds("creator-name").unwrap(),
    );
    assert!(name.left() > cast.right());
    let (view, _, mut narrow) = open(&scratch, WORKER, None, 700., cx);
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
