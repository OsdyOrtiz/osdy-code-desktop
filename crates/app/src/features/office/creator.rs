//! The character creator: names and looks for the bosses and the teammates,
//! and which of them a session has.

use std::path::{Path, PathBuf};
use std::time::Duration;

use gentle_core::office::{
    Face, Frames, Hair, Look, Pose, Rgb, Top,
    world::{CLOTH, CastMember, Characters, HAIR, Lineup, MAX_NAME, SKIN, valid_name},
};
use gpui_kit::component::{
    Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::shared::{
    data_dir,
    i18n::{Message, t},
    ui,
};
use pictures::{Picture, Pictures};

mod pictures;
mod store;
#[cfg(test)]
mod tests;

/// Below this width, in points at 100%, the three columns stack.
const NARROW: f32 = 960.;

const HAIRS: [(Hair, &str); 19] = [
    (Hair::Short, "Short hair"),
    (Hair::Spiky, "Spiky hair"),
    (Hair::Bob, "Bob"),
    (Hair::Long, "Long hair"),
    (Hair::Ponytail, "Ponytail"),
    (Hair::Bun, "Bun"),
    (Hair::Curly, "Curly hair"),
    (Hair::Shaved, "Shaved"),
    (Hair::CenterPart, "Middle part"),
    (Hair::OverShoulder, "Over the shoulder"),
    (Hair::Headband, "Headband"),
    (Hair::LongCurls, "Long curls"),
    (Hair::Waves, "Long waves"),
    (Hair::SweptBob, "Swept bob"),
    (Hair::Quiff, "Quiff"),
    (Hair::Fade, "Fade"),
    (Hair::Crew, "Crew cut"),
    (Hair::SideSwept, "Swept to the side"),
    (Hair::ShortWaves, "Short waves"),
];
const FACES: [(Face, &str); 9] = [
    (Face::Calm, "Relaxed"),
    (Face::Smile, "Smile"),
    (Face::Serious, "Serious"),
    (Face::Freckles, "Freckles"),
    (Face::Beard, "Beard"),
    (Face::Grin, "Grin"),
    (Face::Smirk, "Smirk"),
    (Face::Cool, "Half-closed eyes"),
    (Face::Stubble, "Trimmed beard"),
];
const TOPS: [(Top, &str); 18] = [
    (Top::TShirt, "T-shirt"),
    (Top::Shirt, "Shirt"),
    (Top::Hoodie, "Hoodie"),
    (Top::Suit, "Suit"),
    (Top::LabCoat, "Lab coat"),
    (Top::Overalls, "Overalls"),
    (Top::Dress, "Dress"),
    (Top::Blazer, "Blazer"),
    (Top::SkirtSuit, "Skirt suit"),
    (Top::Blouse, "Blouse"),
    (Top::BeltedBlouse, "Belted blouse"),
    (Top::Sleeveless, "Sleeveless"),
    (Top::StrapDress, "Long dress"),
    (Top::DressShirt, "Shirt and tie"),
    (Top::PocketShirt, "Shirt with a pocket"),
    (Top::PinstripeShirt, "Pinstripe shirt"),
    (Top::Pullover, "Pullover"),
    (Top::HalfZip, "Half-zip pullover"),
];
const FRAMES: [(Frames, &str); 5] = [
    (Frames::Dark, "Dark frames"),
    (Frames::Clear, "Clear frames"),
    (Frames::Gold, "Gold frames"),
    (Frames::Red, "Red frames"),
    (Frames::CatEye, "Cat-eye frames"),
];
// In the order of the palettes.
const SKIN_NAMES: [&str; 6] = [
    "very light skin",
    "light skin",
    "medium skin",
    "tan skin",
    "dark skin",
    "very dark skin",
];
const HAIR_NAMES: [&str; 8] = [
    "black hair",
    "brown hair",
    "copper hair",
    "blond hair",
    "red hair",
    "gray hair",
    "pink hair",
    "blue hair",
];
const CLOTH_NAMES: [&str; 8] = [
    "red",
    "orange",
    "green",
    "turquoise",
    "blue",
    "purple",
    "white",
    "dark gray",
];

type Part<T> = fn(&mut Look) -> &mut T;
const ACCESSORIES: [(Part<bool>, &str); 3] = [
    (|look| &mut look.glasses, "Glasses"),
    (|look| &mut look.headphones, "Headphones"),
    (|look| &mut look.cap, "Cap"),
];

/// How the preview's person poses: pose, seen from behind, frames per
/// second and frames, as in an office.
const VIEWS: [(&str, Pose, bool, f32, usize); 5] = [
    ("Standing", Pose::Idle, false, 1.6, 2),
    ("Walking", Pose::Walk, false, 7., 4),
    ("It needs you", Pose::RaiseHand, false, 1.6, 2),
    ("Resting", Pose::Sit, false, 1.6, 2),
    ("From behind", Pose::Idle, true, 1.6, 2),
];

/// The characters file; none in tests, which pass their own.
pub(crate) fn saved_file() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    data_dir::app().map(|dir| dir.join("office-characters.json"))
}

/// The saved characters. The defaults when there are none, or when the file
/// can't be read: it is left alone, and the creator says so.
pub(crate) fn load(path: Option<&Path>) -> Characters {
    path.map(store::load)
        .and_then(Result::ok)
        .unwrap_or_default()
}

pub(crate) enum CreatorEvent {
    /// The characters as saved and who the session has now; `None` for what
    /// wasn't changed here.
    Saved {
        characters: Option<Box<Characters>>,
        lineup: Option<Lineup>,
    },
    /// Nothing was saved.
    Cancelled,
}

pub(crate) struct CharacterCreator {
    path: Option<PathBuf>,
    /// The characters when the creator opened.
    base: Characters,
    cast: Characters,
    session: String,
    /// Who the session had when the creator opened.
    base_lineup: Lineup,
    lineup: Lineup,
    member: CastMember,
    name: Entity<InputState>,
    view: usize,
    error: Option<Message>,
    pictures: Pictures,
    narrow: bool,
    focus: FocusHandle,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<CreatorEvent> for CharacterCreator {}

impl Focusable for CharacterCreator {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl CharacterCreator {
    /// Opens on `member`. `lineup` is who the session with the office id
    /// `session` has, to choose others.
    pub(crate) fn new(
        path: Option<PathBuf>,
        member: CastMember,
        session: String,
        lineup: Lineup,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (cast, error) = match path.as_deref().map(store::load) {
            Some(Ok(cast)) => (cast, None),
            Some(Err(error)) => (
                Characters::default(),
                Some(Message::with_error(
                    "The saved characters can't be read, so these are the original ones. The file won't be changed: {error}",
                    error,
                )),
            ),
            None => (Characters::default(), None),
        };
        let member = if cast.contains(member) {
            member
        } else {
            CastMember::Boss(0)
        };
        let name = cx.new(|cx| InputState::new(window, cx));
        name.update(cx, |input, cx| {
            input.set_value(cast.name(member).to_owned(), window, cx)
        });
        Self {
            path,
            base: cast.clone(),
            session,
            base_lineup: lineup,
            lineup,
            cast,
            member,
            view: 0,
            error,
            pictures: Pictures::default(),
            narrow: false,
            focus: cx.focus_handle(),
            _subscriptions: [
                cx.subscribe(&name, |this, input, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        *this.cast.name_mut(this.member) = input.read(cx).value().to_string();
                        cx.notify();
                    }
                }),
                cx.on_release_in(window, |this, window, _| this.pictures.drop_images(window)),
            ],
            name,
        }
    }

    /// Show another character. What was changed in this one is kept.
    fn select(&mut self, member: CastMember, window: &mut Window, cx: &mut Context<Self>) {
        self.member = member;
        let name = self.cast.name(member).to_owned();
        self.name
            .update(cx, |input, cx| input.set_value(name, window, cx));
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for member in self.cast.members() {
            let name = self.cast.name(member).trim().to_owned();
            *self.cast.name_mut(member) = name;
        }
        if let Some(member) = self
            .cast
            .members()
            .find(|member| !valid_name(self.cast.name(*member)))
        {
            self.select(member, window, cx);
            self.error = Some(Message::with(
                "Write a name of up to {max} characters.",
                [("{max}", MAX_NAME.to_string())],
            ));
            return;
        }
        // Another window can have chosen since. Before the file is written, so
        // nothing is saved when both choices don't go together.
        let latest = cx
            .try_global::<super::Cast>()
            .and_then(|cast| cast.lineups.get(&self.session).copied())
            .unwrap_or(self.base_lineup);
        let Some(merged) = self.base_lineup.merge(self.lineup, latest) else {
            (self.base_lineup, self.lineup) = (latest, latest);
            self.error = Some(Message::new(
                "Nothing was saved: another window changed who is in this session. Now you see its choice; make yours again if you still want it, and save.",
            ));
            cx.notify();
            return;
        };
        // Choosing who the session has doesn't touch the file.
        let edited = self.cast != self.base;
        let saved = if !edited {
            Ok(self.cast.clone())
        } else if let Some(path) = &self.path {
            store::save(path, &self.base, &self.cast).map_err(|error| error.to_string())
        } else {
            Err(t("no app data folder").to_owned())
        };
        match saved {
            Ok(characters) => {
                self.error = None;
                self.base = characters.clone();
                self.cast = characters.clone();
                cx.emit(CreatorEvent::Saved {
                    characters: edited.then(|| Box::new(characters)),
                    lineup: (self.lineup != self.base_lineup).then_some(merged),
                });
                (self.base_lineup, self.lineup) = (merged, merged);
            }
            Err(error) => {
                self.error = Some(Message::with_error(
                    "The characters weren't saved: {error}",
                    error,
                ));
            }
        }
        cx.notify();
    }

    fn choice(
        &self,
        id: impl Into<SharedString>,
        label: &'static str,
        on: bool,
        change: impl Fn(&mut Look) + 'static,
        cx: &Context<Self>,
    ) -> Button {
        toggle(id, label, on).on_click(cx.listener(move |this, _, _, cx| {
            change(this.cast.look_mut(this.member));
            cx.notify();
        }))
    }

    /// One labelled row of choices for a part of the look.
    fn choices<T: Copy + PartialEq + 'static>(
        &self,
        title: &'static str,
        id: &str,
        options: &[(T, &'static str)],
        part: Part<T>,
        cx: &Context<Self>,
    ) -> Div {
        let mut look = *self.cast.look(self.member);
        let current = *part(&mut look);
        group(
            title,
            options.iter().enumerate().map(|(i, &(value, label))| {
                self.choice(
                    format!("{id}-{i}"),
                    label,
                    current == value,
                    move |look| *part(look) = value,
                    cx,
                )
                .label(t(label))
            }),
        )
    }

    fn swatches(
        &self,
        title: &'static str,
        id: &str,
        colors: &[Rgb],
        names: &[&'static str],
        part: Part<Rgb>,
        cx: &Context<Self>,
    ) -> Div {
        let mut look = *self.cast.look(self.member);
        let current = *part(&mut look);
        group(
            title,
            colors
                .iter()
                .zip(names)
                .enumerate()
                .map(|(i, (&color, &name))| {
                    let fill = rgb(u32::from_be_bytes([0, color.0, color.1, color.2]));
                    self.choice(
                        format!("{id}-{i}"),
                        name,
                        current == color,
                        move |look| *part(look) = color,
                        cx,
                    )
                    .tooltip(t(name))
                    .size(rems(34. / 16.))
                    .p_0p5()
                    .child(div().size_full().rounded_md().bg(fill))
                }),
        )
    }

    fn cast_list(&self, cx: &Context<Self>) -> Div {
        let title = |text| div().text_xs().text_color(ui::muted()).child(text);
        let rows = |members: Vec<CastMember>| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .when(self.narrow, |list| list.flex_row().flex_wrap())
                .children(members.into_iter().map(|member| self.cast_row(member, cx)))
        };
        let mut here = vec![self.lineup.boss];
        here.extend(self.lineup.teammates);
        let others = self.cast.members().filter(|m| !here.contains(m)).collect();
        v_flex()
            .gap_2()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t("Characters")),
            )
            .child(title(t("In this session")))
            .child(rows(here))
            .child(title(t("Available")))
            .child(rows(others))
    }

    /// Who a character is in the session.
    fn caption(&self, member: CastMember) -> String {
        if self.lineup.boss == member {
            return t("This session's boss").to_owned();
        }
        match self.lineup.teammates.iter().position(|m| *m == member) {
            Some(place) => t("Teammate {number}").replace("{number}", &(place + 1).to_string()),
            None => t("Not in this session").to_owned(),
        }
    }

    fn cast_row(&self, member: CastMember, cx: &Context<Self>) -> Button {
        let selected = self.member == member;
        let id = match member {
            CastMember::Boss(i) => format!("creator-boss-{i}"),
            CastMember::Role(role) => format!("creator-role-{}", role as usize),
        };
        let role = self.caption(member);
        let selector = id.clone();
        let name = self.cast.name(member).to_owned();
        Button::new(SharedString::from(id))
            .debug_selector(move || selector.clone())
            .ghost()
            .toggled(selected)
            .accessibility_label(format!("{name}, {role}"))
            .h(rems(3.5))
            .px_1()
            .border_1()
            .border_color(if selected {
                ui::accent()
            } else {
                transparent_black()
            })
            .when(selected, |row| row.bg(ui::raised()))
            .map(|row| {
                if self.narrow {
                    row.w(rems(12.))
                } else {
                    row.w_full()
                }
            })
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .child(div().flex_none().size(rems(3.)).child(pictures::icon(
                        cx.entity(),
                        Picture::Portrait(*self.cast.look(member)),
                        Picture::PORTRAIT,
                    )))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .items_start()
                            .child(div().w_full().text_sm().truncate().child(name))
                            .child(
                                div()
                                    .w_full()
                                    .text_xs()
                                    .text_color(ui::muted())
                                    .truncate()
                                    .child(role),
                            ),
                    ),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.select(member, window, cx)))
    }

    fn stage(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let (_, pose, back, rate, frames) = VIEWS[self.view];
        let frame = if cx.reduce_motion() {
            0
        } else {
            ui::request_frame_in(Duration::from_secs_f32(1. / rate), window, cx);
            ((ui::live_clock() * rate) as usize % frames) as u8
        };
        div()
            .relative()
            .min_w_0()
            .overflow_hidden()
            .rounded_xl()
            .bg(ui::well())
            .child(pictures::stage(
                cx.entity(),
                *self.cast.look(self.member),
                pose,
                frame,
                back,
            ))
            .child(
                h_flex()
                    .absolute()
                    .left_2()
                    .right_2()
                    .bottom_4()
                    .justify_center()
                    .flex_wrap()
                    .gap_1p5()
                    .children(VIEWS.iter().enumerate().map(|(i, &(label, ..))| {
                        toggle(format!("creator-view-{i}"), label, self.view == i)
                            .label(t(label))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.view = i;
                                cx.notify();
                            }))
                    })),
            )
    }

    /// The button that makes the character the session's boss, unless they are.
    fn represents(&self, cx: &Context<Self>) -> AnyElement {
        let member = self.member;
        if self.lineup.boss == member {
            return h_flex()
                .h(rems(34. / 16.))
                .text_sm()
                .child(div().min_w_0().truncate().child(self.caption(member)))
                .into_any_element();
        }
        Button::new("creator-use-boss")
            .debug_selector(|| "creator-use-boss".into())
            .h(rems(34. / 16.))
            .w_full()
            .label(t("Make boss"))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.lineup.assign(member, 0);
                cx.notify();
            }))
            .into_any_element()
    }

    /// The other teammates, for the character to swap places with one or, from
    /// outside the session, to take their place.
    fn replacements(&self, cx: &Context<Self>) -> Div {
        let member = self.member;
        let Lineup { boss, teammates } = self.lineup;
        let (title, action) = if boss == member || teammates.contains(&member) {
            ("Swap places with", "Swap places with {name}")
        } else {
            ("Replace in this session", "Replace {name}")
        };
        let others = teammates.into_iter().zip(1..);
        group(
            title,
            others
                .filter(|(teammate, _)| *teammate != member)
                .map(|(teammate, slot)| {
                    let name = self.cast.name(teammate).to_owned();
                    let id = format!("creator-replace-{}", slot - 1);
                    let selector = id.clone();
                    Button::new(SharedString::from(id))
                        .debug_selector(move || selector.clone())
                        .accessibility_label(t(action).replace("{name}", &name))
                        .label(name)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.lineup.assign(member, slot);
                            cx.notify();
                        }))
                }),
        )
    }

    fn options(&self, cx: &Context<Self>) -> Div {
        let look = *self.cast.look(self.member);
        let column = |title, content: AnyElement| {
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1p5()
                .child(legend(title))
                .child(content)
        };
        v_flex()
            .gap_4()
            .child(
                h_flex()
                    .items_start()
                    .gap_3()
                    .child(column(
                        "Name",
                        ui::field()
                            .debug_selector(|| "creator-name".into())
                            .child(
                                Input::new(&self.name)
                                    .appearance(false)
                                    .small()
                                    .aria_label(t("Name")),
                            )
                            .into_any_element(),
                    ))
                    .child(column("Represents", self.represents(cx))),
            )
            .child(self.replacements(cx))
            .child(group(
                "Body",
                [
                    self.choice("creator-woman", "Woman", look.woman, make_woman, cx)
                        .label(t("Woman")),
                    self.choice("creator-man", "Man", !look.woman, |l| l.woman = false, cx)
                        .label(t("Man")),
                ],
            ))
            .child(self.swatches(
                "Skin",
                "creator-skin",
                &SKIN,
                &SKIN_NAMES,
                |look| &mut look.skin,
                cx,
            ))
            .child(group(
                "Hairstyle",
                HAIRS.iter().enumerate().map(|(i, &(hair, label))| {
                    let bust = Look {
                        hair,
                        glasses: false,
                        headphones: false,
                        cap: false,
                        ..look
                    };
                    let (width, height) = Picture::BUST;
                    self.choice(
                        format!("creator-hair-{i}"),
                        label,
                        look.hair == hair,
                        move |look| look.hair = hair,
                        cx,
                    )
                    .tooltip(t(label))
                    .h_auto()
                    .p_0p5()
                    .child(
                        div()
                            .w(rems(width as f32 / 16.))
                            .h(rems(height as f32 / 16.))
                            .child(pictures::icon(
                                cx.entity(),
                                Picture::Bust(bust),
                                Picture::BUST,
                            )),
                    )
                }),
            ))
            .child(self.swatches(
                "Hair color",
                "creator-hair-color",
                &HAIR,
                &HAIR_NAMES,
                |look| &mut look.hair_color,
                cx,
            ))
            .child(self.choices("Face", "creator-face", &FACES, |look| &mut look.face, cx))
            .child(self.choices("Clothes", "creator-top", &TOPS, |look| &mut look.top, cx))
            .child(self.swatches(
                "Clothes color",
                "creator-top-color",
                &CLOTH,
                &CLOTH_NAMES,
                |look| &mut look.top_color,
                cx,
            ))
            .child(self.swatches(
                "Pants color",
                "creator-legs-color",
                &CLOTH,
                &CLOTH_NAMES,
                |look| &mut look.legs_color,
                cx,
            ))
            // These don't show it.
            .when(
                !matches!(
                    look.top,
                    Top::TShirt | Top::Hoodie | Top::Overalls | Top::Dress
                ),
                |options| {
                    options.child(self.swatches(
                        "Detail color",
                        "creator-detail-color",
                        &CLOTH,
                        &CLOTH_NAMES,
                        |look| &mut look.detail_color,
                        cx,
                    ))
                },
            )
            .child(group(
                "Accessories",
                ACCESSORIES.iter().enumerate().map(|(i, &(part, label))| {
                    let on = *part(&mut look.clone());
                    self.choice(
                        format!("creator-accessory-{i}"),
                        label,
                        on,
                        move |look| *part(look) = !on,
                        cx,
                    )
                    .label(t(label))
                }),
            ))
            .when(look.glasses, |options| {
                options.child(self.choices(
                    "Frames",
                    "creator-frames",
                    &FRAMES,
                    |look| &mut look.frames,
                    cx,
                ))
            })
    }

    fn footer(&self, cx: &Context<Self>) -> Div {
        v_flex()
            .flex_none()
            .gap_2()
            .pt_3()
            .when_some(self.error.as_ref(), |footer, error| {
                footer.child(
                    div()
                        .debug_selector(|| "creator-error".into())
                        .text_xs()
                        .text_color(ui::danger())
                        .child(error.render()),
                )
            })
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("creator-random")
                            .debug_selector(|| "creator-random".into())
                            .ghost()
                            .label(t("Surprise me"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let mut dice = [0; 16];
                                if getrandom::fill(&mut dice).is_ok() {
                                    *this.cast.look_mut(this.member) = random_look(dice);
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        Button::new("creator-cancel")
                            .debug_selector(|| "creator-cancel".into())
                            .ghost()
                            .label(t("Cancel"))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(CreatorEvent::Cancelled))),
                    )
                    .child(
                        Button::new("creator-save")
                            .debug_selector(|| "creator-save".into())
                            .primary()
                            .flex_1()
                            .label(t("Save characters"))
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    ),
            )
    }

    /// Stack the columns when they don't fit side by side.
    fn measure(&self, cx: &Context<Self>) -> impl IntoElement {
        let (narrow, view) = (self.narrow, cx.weak_entity());
        canvas(
            move |bounds, window, cx| {
                let now = bounds.size.width / window.rem_size() * 16. < NARROW;
                if now != narrow {
                    window.defer(cx, move |_, cx| {
                        let _ = view.update(cx, |view, cx| {
                            view.narrow = now;
                            cx.notify();
                        });
                    });
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0()
    }
}

fn toggle(id: impl Into<SharedString>, label: &'static str, on: bool) -> Button {
    let id = id.into();
    let selector = id.to_string();
    Button::new(id)
        .debug_selector(move || selector.clone())
        .toggled(on)
        .accessibility_label(t(label))
        .border_color(if on {
            ui::accent()
        } else {
            transparent_black()
        })
        .bg(if on { ui::raised() } else { ui::surface() })
}

fn legend(title: &'static str) -> Div {
    div().text_xs().text_color(ui::muted()).child(t(title))
}

fn group(title: &'static str, choices: impl IntoIterator<Item = Button>) -> Div {
    v_flex()
        .gap_1p5()
        .child(legend(title))
        .child(h_flex().flex_wrap().gap_1p5().children(choices))
}

fn make_woman(look: &mut Look) {
    look.woman = true;
    if matches!(look.face, Face::Beard | Face::Stubble) {
        look.face = Face::Calm;
    }
}

fn random_look(dice: [u8; 16]) -> Look {
    fn pick<T: Copy>(options: &[T], die: u8) -> T {
        options[usize::from(die) % options.len()]
    }
    let mut look = Look {
        woman: false,
        skin: pick(&SKIN, dice[0]),
        hair: pick(&HAIRS, dice[1]).0,
        hair_color: pick(&HAIR, dice[2]),
        face: pick(&FACES, dice[3]).0,
        top: pick(&TOPS, dice[4]).0,
        top_color: pick(&CLOTH, dice[5]),
        legs_color: pick(&CLOTH, dice[6]),
        detail_color: pick(&CLOTH, dice[7]),
        glasses: false,
        headphones: false,
        cap: false,
        frames: pick(&FRAMES, dice[11]).0,
    };
    if dice[8].is_multiple_of(2) {
        make_woman(&mut look);
    }
    // Two in five wear something.
    if dice[9] % 5 < 2 {
        *pick(&ACCESSORIES, dice[10]).0(&mut look) = true;
    }
    look
}

impl Render for CharacterCreator {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::shared::diagnostics::render("CharacterCreator");
        self.pictures.sweep(window);
        let panel = || v_flex().rounded_xl().bg(ui::panel()).p_4();
        let stage = self.stage(window, cx);
        let content = if self.narrow {
            v_flex()
                .id("creator-page")
                .size_full()
                .overflow_y_scroll()
                .gap_1p5()
                .child(panel().flex_none().child(self.cast_list(cx)))
                .child(stage.flex_none().h(rems(24.)))
                .child(
                    panel()
                        .flex_none()
                        .child(self.options(cx))
                        .child(self.footer(cx)),
                )
        } else {
            div()
                .id("creator-columns")
                .size_full()
                .flex()
                .gap_1p5()
                .child(
                    panel()
                        .id("creator-cast")
                        .flex_none()
                        .w(rems(15.))
                        .overflow_y_scroll()
                        .child(self.cast_list(cx)),
                )
                .child(stage.flex_1())
                .child(
                    panel()
                        .flex_none()
                        .w(rems(27.))
                        .child(
                            div()
                                .id("creator-options")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .child(self.options(cx)),
                        )
                        .child(self.footer(cx)),
                )
        };
        div()
            .relative()
            .size_full()
            .track_focus(&self.focus)
            .text_color(ui::fg())
            .child(self.measure(cx))
            .child(content)
    }
}
