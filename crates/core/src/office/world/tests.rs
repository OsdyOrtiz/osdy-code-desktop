use super::*;
use crate::office::{Annex, Pose, Prop, art};

fn session(id: &str) -> SessionState {
    SessionState {
        id: id.into(),
        started: true,
        running: false,
        needs_you: false,
        helpers: vec![],
    }
}

fn helpers(count: usize) -> Vec<HelperState> {
    (0..count)
        .map(|i| HelperState {
            id: i.to_string(),
            agent: "gentle-ai-worker".into(),
            queued: false,
        })
        .collect()
}

/// Long enough to cross the whole office, waiting for others on the way.
fn advance(world: &mut World) {
    for _ in 0..250 {
        world.step(0.1);
    }
}

fn people(world: &World) -> Vec<Item> {
    world
        .draw_list(None)
        .into_iter()
        .filter(|item| matches!(item.key, SpriteKey::Person { .. }))
        .collect()
}

fn screens(world: &World) -> Vec<Option<u8>> {
    world
        .draw_list(None)
        .into_iter()
        .filter_map(|item| match item.key {
            SpriteKey::Prop {
                prop: Prop::Desk { screen },
                ..
            } => Some(screen),
            _ => None,
        })
        .collect()
}

fn tag(world: &World, id: &str) -> Option<(i32, i32)> {
    world
        .helper_tags("a")
        .into_iter()
        .find_map(|(who, at)| (who == id).then_some(at))
}

#[test]
fn recognizes_roles_with_and_without_the_profile_prefix() {
    for (name, role) in [
        ("explore", Role::Explorer),
        ("gentle-ai-explore", Role::Explorer),
        ("gentle-ai-worker", Role::Worker),
        ("jd-fix-agent", Role::Worker),
        ("gentle-ai-verify", Role::Verifier),
        ("jd-judge-code", Role::Reviewer),
        ("gentle-ai-review-quality", Role::Reviewer),
        ("custom-worker", Role::Other),
        ("review", Role::Other),
        ("gentle-ai-gentle-ai-worker", Role::Other),
    ] {
        assert_eq!(role_of(name), role, "{name}");
    }
}

#[test]
fn assigns_unused_then_least_used_bosses_and_keeps_open_assignments() {
    let cast = Characters::default();
    // Osdy, Romario, Mario, Lisha and Nohelia.
    let bosses = [0, 4, 2, 1, 5].map(CastMember::Boss);
    let boss = |world: &World, id: &str| world.lineup(id).map(|lineup| lineup.boss);
    let count = bosses.len();
    let mut sessions: Vec<_> = (0..count + 3).map(|i| session(&i.to_string())).collect();
    let mut world = World::new(cast);
    world.sync(&sessions);
    for (i, session) in sessions.iter().enumerate() {
        assert_eq!(boss(&world, &session.id), Some(bosses[i % count]));
    }
    sessions.remove(1);
    sessions.remove(0);
    sessions.push(session("new"));
    world.sync(&sessions);
    assert_eq!(boss(&world, "0"), None);
    let second_cycle = (count + 1).to_string();
    assert_eq!(boss(&world, &second_cycle), Some(bosses[1]));
    assert_eq!(boss(&world, "new"), Some(bosses[0]));
    let mut lineup = world.lineup(&second_cycle).unwrap();
    lineup.assign(CastMember::Boss(6), 0);
    world.set_lineup(&second_cycle, lineup);
    // Whoever isn't in the rotation doesn't alter it.
    sessions.push(session("last"));
    world.sync(&sessions);
    assert_eq!(world.lineup(&second_cycle), Some(lineup));
    assert_eq!(boss(&world, "last"), Some(bosses[1]));
}

#[test]
fn each_office_has_the_people_chosen_for_it() {
    use CastMember::{Boss, Role as Of};
    let cast = Characters::default();
    let usual = |boss| Lineup {
        boss: Boss(boss),
        teammates: Role::ALL.map(Of),
    };
    let mut sessions = [session("a"), session("b")];
    sessions[0].helpers = helpers(7);
    let mut world = World::new(cast.clone());
    world.sync(&sessions);
    assert_eq!(world.lineup("a"), Some(usual(0)));
    assert_eq!(world.lineup("none"), None);
    let tags = world.helper_tags("a");
    let visitors = names(&world, 5..7);

    // A teammate runs the office and its boss is one of the team.
    let chosen = Lineup {
        boss: Of(Role::Verifier),
        teammates: [Boss(8), Of(Role::Worker), Boss(0), Boss(4), Boss(6)],
    };
    world.set_lineup("a", chosen);
    // Someone twice, nobody or no such office change nothing.
    let mut wrong = [chosen; 4];
    wrong[0].teammates[0] = Boss(6);
    wrong[1].teammates[0] = chosen.boss;
    wrong[2].teammates[0] = Boss(9);
    wrong[3].boss = Boss(usize::MAX);
    for lineup in wrong {
        world.set_lineup("a", lineup);
    }
    world.set_lineup("none", chosen);
    assert_eq!(world.lineup("a"), Some(chosen));
    assert_eq!(world.lineup("b"), Some(usual(4)));

    // They take over the tasks, right where they were.
    assert_eq!(world.helper_tags("a"), tags);
    let team = chosen.teammates;
    assert_eq!(names(&world, 0..5), team.map(|who| cast.name(who)));
    assert_eq!(names(&world, 5..7), visitors);
    let drawn = |world: &World| {
        let boss = *world.characters().look(chosen.boss);
        assert!(people(world).iter().any(|item| {
            matches!(item.key, SpriteKey::Person { look, pose: Pose::Type, back: false, .. }
                if look == boss)
        }));
        for (job, who) in team.into_iter().enumerate() {
            let (x, y) = tag(world, &job.to_string()).unwrap();
            let look = *world.characters().look(who);
            assert_eq!(world.helper_person("a", &job.to_string()).unwrap().1, look);
            assert!(people(world).iter().any(|item| item.at == (x, y - 9)
                && matches!(item.key, SpriteKey::Person { look: l, .. } if l == look)));
        }
    };
    drawn(&world);

    // Kept with new sessions, edited looks and in another view.
    world.sync(&sessions);
    let mut edited = cast.clone();
    edited.look_mut(Boss(8)).cap = true;
    *edited.name_mut(Boss(8)) = "Beto".into();
    world.set_characters(edited);
    assert_eq!(names(&world, 0..1), ["Beto"]);
    drawn(&world);
    let mut other = World::new(cast);
    other.sync_from(world.assignments(), &sessions);
    assert_eq!(other.lineup("a"), Some(chosen));
    assert_eq!(other.lineup("b"), Some(usual(4)));
    assert!(other.assignments() == world.assignments());
}

#[test]
fn uses_role_looks_and_refreshes_them_without_reseating_people() {
    let mut cast = Characters::default();
    let mut s = session("a");
    s.helpers = helpers(5);
    for (helper, name) in
        s.helpers
            .iter_mut()
            .zip(["explore", "worker", "verify", "review-code", "custom"])
    {
        helper.agent = name.into();
    }
    let mut world = World::new(cast.clone());
    world.sync(&[s]);
    let tags = world.helper_tags("a");
    for (i, look) in cast.roles.into_iter().enumerate() {
        let at = tag(&world, &i.to_string()).unwrap();
        assert!(people(&world).iter().any(|item| {
            item.at == (at.0, at.1 - 9)
                && matches!(item.key, SpriteKey::Person { look: l, pose: Pose::Type, .. } if l == look)
        }));
    }
    cast.roles.swap(0, 1);
    cast.bosses.swap(0, 1);
    let at = tag(&world, "0").unwrap();
    world.set_characters(cast.clone());
    assert_eq!(world.helper_tags("a"), tags);
    let items = people(&world);
    assert!(items.iter().any(|item| {
        item.at == (at.0, at.1 - 9)
            && matches!(item.key, SpriteKey::Person { look, .. } if look == cast.roles[0])
    }));
    assert!(items.iter().any(|item| {
        matches!(item.key, SpriteKey::Person { look, pose: Pose::Type, back: false, .. }
            if look == cast.bosses[0])
    }));
}

#[test]
fn pairs_the_prototype_themes_and_accents_and_keeps_them_when_reordered() {
    use crate::office::{Rgb, Theme};
    let mut sessions: Vec<_> = (0..8).map(|i| session(&i.to_string())).collect();
    let mut world = World::new(Characters::default());
    let rooms = |world: &World| {
        world
            .draw_list(None)
            .into_iter()
            .filter_map(|item| match item.key {
                SpriteKey::Room { theme, accent } => Some((theme, accent)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    world.sync(&sessions);
    let expected = [
        (Theme::Night, Rgb(0x58, 0xc8, 0xd0)),
        (Theme::Day, Rgb(0xb8, 0x3c, 0x5c)),
        (Theme::Forest, Rgb(0x3c, 0x7c, 0x60)),
        (Theme::Sea, Rgb(0x3a, 0x8a, 0xa8)),
        (Theme::Cherry, Rgb(0xa8, 0x48, 0x68)),
        (Theme::Night, Rgb(0xd0, 0x88, 0x30)),
        (Theme::Day, Rgb(0x68, 0x58, 0xa8)),
        (Theme::Sea, Rgb(0x3c, 0x8c, 0x6c)),
    ];
    assert_eq!(rooms(&world), expected);
    sessions.reverse();
    world.sync(&sessions);
    assert_eq!(
        rooms(&world),
        expected.into_iter().rev().collect::<Vec<_>>()
    );
}

#[test]
fn first_sync_seats_helpers_and_lights_their_desks_immediately() {
    let mut s = session("a");
    s.helpers = helpers(2);
    let mut world = World::new(Characters::default());
    world.sync(&[s]);
    assert!(!world.is_moving());
    assert_eq!(tag(&world, "0"), Some((49, 51)));
    assert_eq!(tag(&world, "1"), Some((14, 68)));
    assert_eq!(people(&world).len(), 6);
    assert_eq!(screens(&world).iter().filter(|s| s.is_some()).count(), 2);
}

#[test]
fn full_desks_and_queue_use_two_sofa_spots_then_promote_oldest_eligible() {
    let mut s = session("a");
    s.helpers = helpers(8);
    s.helpers[5].queued = true;
    let mut world = World::new(Characters::default());
    world.sync(&[s.clone()]);
    assert_eq!(
        screens(&world).iter().filter(|s| s.is_some()).count(),
        DESKS
    );
    assert_eq!(tag(&world, "5"), Some((-70, 54)));
    assert_eq!(tag(&world, "6"), Some((-54, 62)));
    assert_eq!(tag(&world, "7"), None);

    s.helpers[1].queued = true;
    s.helpers.remove(0);
    s.helpers.reverse(); // Snapshot order must not change waiting age.
    world.sync(&[s.clone()]);
    assert_eq!(screens(&world).iter().filter(|s| s.is_some()).count(), 4);
    advance(&mut world);
    assert_eq!(tag(&world, "6"), Some((49, 51)));
    assert_eq!(tag(&world, "1"), Some((14, 68)));
    assert_eq!(tag(&world, "5"), Some((-70, 54)));
    assert_eq!(tag(&world, "7"), Some((-54, 62)));

    s.helpers.retain(|h| h.id != "1");
    s.helpers.iter_mut().find(|h| h.id == "5").unwrap().queued = false;
    world.sync(&[s]);
    advance(&mut world);
    assert_eq!(tag(&world, "5"), Some((14, 68)));
    assert_eq!(tag(&world, "7"), Some((-54, 62)));
}

#[test]
fn a_queued_helper_with_a_free_desk_waits_until_it_can_run() {
    let mut s = session("a");
    s.helpers = helpers(1);
    s.helpers[0].queued = true;
    let mut world = World::new(Characters::default());
    world.sync(&[s.clone()]);
    assert_eq!(tag(&world, "0"), Some((-70, 54)));
    assert_eq!(screens(&world), vec![None; DESKS]);
    s.helpers[0].queued = false;
    world.sync(&[s]);
    assert!(world.is_moving());
    assert_eq!(screens(&world), vec![None; DESKS]);
    advance(&mut world);
    assert_eq!(tag(&world, "0"), Some((49, 51)));
    assert_eq!(screens(&world).into_iter().flatten().count(), 1);
}

#[test]
fn later_helpers_walk_to_work_and_back_and_only_seated_helpers_light_screens() {
    let mut s = session("a");
    let mut world = World::new(Characters::default());
    world.sync(&[s.clone()]);
    assert!(!world.is_moving());
    s.helpers = helpers(1);
    world.sync(&[s.clone()]);
    assert!(world.is_moving());
    // From the annex, where that teammate was.
    assert_eq!(tag(&world, "0"), Some((-99, 99)));
    assert_eq!(screens(&world), vec![None; DESKS]);
    world.step(0.1);
    assert!(people(&world).iter().any(|item| item.at == (-96, 98)
        && matches!(
            item.key,
            SpriteKey::Person {
                pose: Pose::Walk,
                back: false,
                flip: false,
                ..
            }
        )));
    assert!(
        world
            .draw_list(None)
            .iter()
            .any(|i| i.key == SpriteKey::Shadow && i.at == (-96, 98))
    );
    advance(&mut world);
    assert_eq!(tag(&world, "0"), Some((49, 51)));
    assert_eq!(screens(&world).into_iter().flatten().count(), 1);

    s.helpers.clear();
    world.sync(&[s]);
    assert_eq!(world.working_helpers("a"), 0);
    assert_eq!(screens(&world), vec![None; DESKS]);
    assert_eq!(tag(&world, "0"), None);
    // Still there, on their feet.
    assert!(people(&world).iter().any(|item| item.at == (49, 48)
        && matches!(
            item.key,
            SpriteKey::Person {
                pose: Pose::Walk,
                ..
            }
        )));
    advance(&mut world);
    assert!(people(&world).iter().all(|item| item.at != (49, 42)));
    assert_eq!(people(&world).len(), 6);
}

#[test]
fn walking_stays_on_the_side_lane_until_the_aisle_behind_the_desk() {
    let mut s = session("a");
    let mut world = World::new(Characters::default());
    world.sync(&[s.clone()]);
    s.helpers = helpers(1);
    world.sync(&[s]);
    let mut seen = 0;
    for _ in 0..100 {
        let (px, py) = tag(&world, "0").unwrap();
        // Invert the projection; one pixel of rounding in both axes is enough.
        let (u, v) = (px as f32 / 16., (py - 3) as f32 / 8.);
        let (x, y) = ((u + v) / 2., (v - u) / 2.);
        if (2.5..6.9).contains(&y) {
            assert!((x - 3.2).abs() < 0.1, "walker left the lane at {x}");
            seen += 1;
        }
        world.step(0.1);
    }
    assert!(seen > 10);
    advance(&mut world);
    assert_eq!(tag(&world, "0"), Some((49, 51)));
}

#[test]
fn session_removal_drops_the_room_and_all_its_walkers() {
    let mut a = session("a");
    let b = session("b");
    let mut world = World::new(Characters::default());
    world.sync(&[a.clone(), b.clone()]);
    a.helpers = helpers(1);
    world.sync(&[a, b.clone()]);
    assert!(world.is_moving());
    world.sync(&[b]);
    assert!(!world.is_moving());
    assert_eq!(world.sign("a"), None);
    assert_eq!(world.sign("b"), Some((0, -48)));
    assert!(world.helper_tags("a").is_empty());
    assert_eq!(people(&world).len(), 6);
}

#[test]
fn clips_large_steps_and_uses_only_simulation_time_for_frames() {
    let mut s = session("a");
    s.helpers = helpers(3);
    let mut a = World::new(Characters::default());
    let mut b = World::new(Characters::default());
    a.sync(&[s.clone()]);
    b.sync(&[s.clone()]);
    assert_eq!(a.draw_list(None), b.draw_list(None));
    let before = screens(&a);
    assert!(
        before
            .windows(2)
            .any(|pair| matches!(pair, [Some(l), Some(r)] if l != r))
    );
    for _ in 0..4 {
        a.step(0.1);
    }
    assert!(before.iter().zip(screens(&a)).all(|(old, new)| match old {
        Some(i) => new == Some((i + 1) % art::SCREEN_FRAMES),
        None => new.is_none(),
    }));

    for _ in 0..4 {
        b.step(0.1);
    }
    let mut empty = session("new");
    a.sync(&[s.clone(), empty.clone()]);
    b.sync(&[s.clone(), empty.clone()]);
    empty.helpers = helpers(2);
    a.sync(&[s.clone(), empty.clone()]);
    b.sync(&[s, empty]);
    a.step(900.);
    b.step(0.1);
    assert_eq!(a.draw_list(None), b.draw_list(None));
}

#[test]
fn uses_the_prototype_typing_breathing_and_walk_frame_rates() {
    let mut s = session("a");
    let mut world = World::new(Characters::default());
    world.sync(&[s.clone()]);
    let starts = people(&world);
    for _ in 0..6 {
        world.step(0.1);
    }
    world.step(0.025); // One breathing frame.
    assert_ne!(people(&world)[0].key, starts[0].key);

    s.running = true;
    world.sync(&[s.clone()]);
    let typing = people(&world)[0].key;
    world.step(0.1);
    world.step(0.1); // One typing frame.
    assert_ne!(people(&world)[0].key, typing);

    s.helpers = helpers(1);
    world.sync(&[s]);
    let frame = |world: &World| {
        people(world)
            .into_iter()
            .find_map(|item| match item.key {
                SpriteKey::Person {
                    pose: Pose::Walk,
                    frame,
                    ..
                } => Some(frame),
                _ => None,
            })
            .unwrap()
    };
    let start = frame(&world);
    world.step(0.1);
    world.step(1. / 7. - 0.1);
    assert_eq!(frame(&world), (start + 1) % 4);
}

#[test]
fn overview_fits_one_four_and_eight_at_the_largest_integer_scale() {
    for (count, scale) in [(1, 6), (4, 3), (8, 2)] {
        let sessions: Vec<_> = (0..count).map(|i| session(&i.to_string())).collect();
        let mut world = World::new(Characters::default());
        world.sync(&sessions);
        let camera = world.place((2080., 1760.), None, 8);
        assert_eq!(camera.scale, scale, "{count} sessions");
        for s in &sessions {
            let (x, y) = world.sign(&s.id).unwrap();
            let x = x + camera.origin.0;
            let y = y + camera.origin.1 + WALL_HEIGHT as i32 + 4;
            assert!((x - 180) * scale as i32 >= 0);
            assert!((x + 148) * scale as i32 <= 2080);
            assert!((y - 48) * scale as i32 >= 0);
            assert!((y + 162) * scale as i32 <= 1760);
        }
    }
}

#[test]
fn uses_more_than_four_columns_when_they_make_the_offices_larger() {
    let mut world = World::new(Characters::default());
    let sessions: Vec<_> = (0..20).map(|i| session(&i.to_string())).collect();
    world.sync(&sessions);
    // A panorama: four columns fit at 1.
    assert_eq!(world.place((8000., 1250.), None, 8).scale, 2);
}

#[test]
fn a_crowded_overview_scrolls_to_every_office_and_no_further() {
    let mut world = World::new(Characters::default());
    let sessions: Vec<_> = (0..20).map(|i| session(&i.to_string())).collect();
    world.sync(&sessions);
    let viewport = (1024., 768.);
    assert_eq!(world.place(viewport, None, 8).scale, 1);
    for s in &sessions {
        // Bring the office's centre to the viewport's, as far as it goes.
        let camera = world.place(viewport, None, 8);
        let (x, y) = world.sign(&s.id).unwrap();
        let (x, y) = (x + camera.origin.0 - 16, y + camera.origin.1 + 105);
        world.scroll((512. - x as f32, 384. - y as f32));
        let camera = world.place(viewport, None, 8);
        let (x, y) = world.sign(&s.id).unwrap();
        let (x, y) = (x + camera.origin.0, y + camera.origin.1);
        assert!(x - 180 >= 0 && x + 148 <= 1024, "{} at {x}", s.id);
        assert!(y >= 0 && y + 210 <= 768, "{} at {y}", s.id);
        let room = (x as f32 + 16., y as f32 + 104.);
        assert_eq!(world.hit(&camera, room), Some(s.id.as_str()));
    }

    let viewport = (400., 300.);
    // Past an edge, nothing accumulates: the way back starts at once.
    world.scroll((1e6, 1e6));
    let corner = world.place(viewport, None, 8);
    world.scroll((1e6, 1e6));
    assert_eq!(world.place(viewport, None, 8), corner);
    world.scroll((-10., -10.));
    let back = world.place(viewport, None, 8);
    assert_eq!(back.origin, (corner.origin.0 - 10, corner.origin.1 - 10));
    // One office is centred, and the overview comes back where it was.
    world.place(viewport, Some("7"), 8);
    assert_eq!(world.place(viewport, None, 8), back);
}

#[test]
fn an_overview_that_fits_stays_centred() {
    let mut world = World::new(Characters::default());
    world.sync(&[session("a"), session("b")]);
    let camera = world.place((2080., 1760.), None, 8);
    world.scroll((300., -300.));
    assert_eq!(world.place((2080., 1760.), None, 8), camera);
}

#[test]
fn focus_centres_the_office_and_an_undersized_viewport_still_centres_at_one() {
    let mut world = World::new(Characters::default());
    world.sync(&[session("a"), session("b"), session("c"), session("d")]);
    let camera = world.place((2080., 1760.), Some("d"), 5);
    let (x, y) = world.sign("d").unwrap();
    assert_eq!(camera.scale, 5);
    assert!(((x + camera.origin.0 - 16) * 5 - 1040).abs() <= 3);
    assert!(((y + camera.origin.1 + 105) * 5 - 880).abs() <= 3);
    let small = world.place((100., 100.), Some("d"), 8);
    let (x, y) = world.sign("d").unwrap();
    assert_eq!(small.scale, 1);
    assert_eq!(x + small.origin.0 - 16, 50);
    assert_eq!(y + small.origin.1 + 105, 50);
}

#[test]
fn hit_inverts_the_device_camera_for_each_office_and_rejects_outside() {
    let sessions = [session("a"), session("b"), session("c"), session("d")];
    let mut world = World::new(Characters::default());
    world.sync(&sessions);
    let camera = world.place((2080., 1760.), None, 8);
    for s in &sessions {
        let (x, y) = world.sign(&s.id).unwrap();
        let scale = camera.scale as f32;
        let point = (
            (x + camera.origin.0 + 16) as f32 * scale,
            (y + camera.origin.1 + 104) as f32 * scale,
        );
        assert_eq!(world.hit(&camera, point), Some(s.id.as_str()));
    }
    assert_eq!(world.hit(&camera, (0., 0.)), None);
}

#[test]
fn a_layout_change_translates_walkers_and_their_routes_with_the_room() {
    let mut a = session("a");
    let b = session("b");
    let mut world = World::new(Characters::default());
    world.sync(&[b.clone(), a.clone()]);
    a.helpers = helpers(1);
    world.sync(&[b.clone(), a.clone()]);
    let relative = |world: &World| {
        let (x, y) = world.sign("a").unwrap();
        let (tx, ty) = tag(world, "0").unwrap();
        (tx - x, ty - y)
    };
    let before = relative(&world);
    world.place((2080., 600.), None, 8);
    assert_eq!(relative(&world), before);
    world.sync(&[a, b]);
    assert_eq!(relative(&world), before);
    advance(&mut world);
    assert_eq!(tag(&world, "0"), Some((49, 51)));
}

#[test]
fn draws_rooms_then_annexes_and_rugs_and_places_people_between_the_correct_furniture() {
    let mut s = session("a");
    s.helpers = helpers(DESKS);
    let mut world = World::new(Characters::default());
    world.sync(&[s, session("b")]);
    let items = world.draw_list(None);
    assert!(
        items[..2]
            .iter()
            .all(|i| matches!(i.key, SpriteKey::Room { .. }))
    );
    assert!(items[2..8].iter().all(|i| {
        matches!(
            i.key,
            SpriteKey::Prop {
                prop: Prop::Annex { .. } | Prop::Rug,
                ..
            }
        )
    }));
    let person_index = |at| {
        items
            .iter()
            .position(|i| i.at == at && matches!(i.key, SpriteKey::Person { .. }))
            .unwrap()
    };
    let prop_index = |at, kind| {
        items
            .iter()
            .position(|i| {
                i.at == at
                    && matches!(i.key, SpriteKey::Prop { prop, .. }
                        if std::mem::discriminant(&prop) == std::mem::discriminant(&kind))
            })
            .unwrap()
    };
    for (desk, person, chair) in [
        ((51, 32), (49, 42), (44, 42)),
        ((16, 50), (14, 59), (9, 60)),
        ((90, 51), (87, 61), (82, 61)),
        ((54, 69), (52, 78), (47, 79)),
        ((-19, 67), (-22, 77), (-26, 77)),
    ] {
        let who = person_index(person);
        assert!(
            prop_index(desk, Prop::Desk { screen: None }) < who,
            "{desk:?}"
        );
        assert!(who < prop_index(chair, Prop::Chair), "{chair:?}");
    }
    assert!(person_index((2, 15)) < prop_index((-22, 18), Prop::BossDesk));
}

#[test]
fn focused_office_is_undimmed_and_painted_after_the_dimmed_offices() {
    let mut world = World::new(Characters::default());
    world.sync(&[session("a"), session("b")]);
    let overview = world.draw_list(None);
    assert!(!overview.is_empty());
    assert!(overview.iter().all(|i| !i.dimmed));
    let focused = world.draw_list(Some("a"));
    let split = focused.iter().position(|i| !i.dimmed).unwrap();
    assert!(split > 0);
    assert!(focused[split..].iter().all(|i| !i.dimmed));
    assert_eq!(focused[split].at, (0, 0));
    assert!(matches!(focused[split].key, SpriteKey::Room { .. }));
}

#[test]
fn not_started_offices_still_exist_but_are_empty_and_dimmed() {
    let mut s = session("a");
    s.started = false;
    s.helpers = helpers(2);
    let mut world = World::new(Characters::default());
    world.sync(&[s]);
    assert!(!world.is_moving());
    assert!(people(&world).is_empty());
    assert!(world.helper_tags("a").is_empty());
    assert_eq!(screens(&world), vec![None; DESKS]);
    let items = world.draw_list(Some("a"));
    assert!(items.iter().all(|i| i.dimmed));
    assert!(matches!(items[0].key, SpriteKey::Room { .. }));
    assert_eq!(world.sign("a"), Some((0, -48)));
}

#[test]
fn boss_raises_a_hand_over_typing_and_sits_when_idle() {
    let mut s = session("a");
    let mut world = World::new(Characters::default());
    let boss_pose = |world: &World| match people(world)[0].key {
        SpriteKey::Person { pose, .. } => pose,
        _ => unreachable!(),
    };
    world.sync(&[s.clone()]);
    assert_eq!(boss_pose(&world), Pose::Sit);
    s.running = true;
    world.sync(&[s.clone()]);
    assert_eq!(boss_pose(&world), Pose::Type);
    s.needs_you = true;
    world.sync(&[s.clone()]);
    assert_eq!(boss_pose(&world), Pose::RaiseHand);
    s.needs_you = false;
    s.running = false;
    s.helpers = helpers(1);
    s.helpers[0].queued = true;
    world.sync(&[s]);
    assert_eq!(boss_pose(&world), Pose::Type);
}

/// Everyone but the boss, by their look.
fn looks(world: &World) -> Vec<Look> {
    let boss = *world.characters().look(world.lineup("a").unwrap().boss);
    let looks = people(world).into_iter().map(|item| match item.key {
        SpriteKey::Person { look, .. } => look,
        _ => unreachable!(),
    });
    looks.filter(|look| *look != boss).collect()
}

fn sorted(mut names: Vec<String>) -> Vec<String> {
    names.sort();
    names
}

fn names(world: &World, jobs: std::ops::Range<usize>) -> Vec<String> {
    jobs.map(|job| {
        let (name, _) = world.helper_person("a", &job.to_string()).unwrap();
        name.to_owned()
    })
    .collect()
}

/// The left and right annexes of every office, in order.
fn annexes_drawn(world: &World) -> Vec<(Annex, u8)> {
    world
        .draw_list(None)
        .into_iter()
        .filter_map(|item| match item.key {
            SpriteKey::Prop {
                prop: Prop::Annex { room, frame },
                ..
            } => Some((room, frame)),
            _ => None,
        })
        .collect()
}

#[test]
fn an_idle_office_has_its_five_teammates_and_uses_both_annexes() {
    let mut world = World::new(Characters::default());
    world.sync(&[session("a")]);
    let here = looks(&world);
    assert_eq!(here.len(), 5);
    for look in world.characters().roles {
        assert!(here.contains(&look));
    }
    assert_eq!(world.working_helpers("a"), 0);
    assert!(world.helper_tags("a").is_empty());
    assert_eq!(screens(&world), vec![None; DESKS]);
    assert!(!world.is_moving());
    assert!(
        annexes_drawn(&world)
            .iter()
            .all(|(_, frame)| (1..=3).contains(frame))
    );
    let at = |place: Pose, at| {
        people(&world).iter().any(|item| {
            item.at == at && matches!(item.key, SpriteKey::Person { pose, .. } if pose == place)
        })
    };
    assert!(at(Pose::Read, (-99, 96)));
    assert!(at(Pose::Type, (69, 126)));
}

#[test]
fn each_session_has_its_own_pair_of_rooms() {
    let mut world = World::new(Characters::default());
    let sessions = ["a", "b", "c", "d"].map(session);
    world.sync(&sessions);
    let rooms = |world: &World| {
        let drawn = annexes_drawn(world).into_iter();
        drawn.map(|(room, _)| room).collect::<Vec<_>>()
    };
    let all = [
        [Annex::Meeting, Annex::Arcade],
        [Annex::Archive, Annex::Lounge],
        [Annex::Meeting, Annex::Lounge],
        [Annex::Meeting, Annex::Arcade],
    ];
    assert_eq!(rooms(&world), all.concat());
    // The others keep theirs when a session closes.
    world.sync(&sessions[1..]);
    assert_eq!(rooms(&world), all[1..].concat());
}

#[test]
fn three_workers_are_three_people_who_keep_their_tasks() {
    let mut s = session("a");
    s.helpers = helpers(3);
    let mut world = World::new(Characters::default());
    world.sync(&[s.clone()]);
    let had = names(&world, 0..3);
    assert_eq!(had, ["Maryury", "Udaldo", "Daniela"]);
    for job in 0..3 {
        let job = job.to_string();
        let (x, y) = tag(&world, &job).unwrap();
        let (_, look) = world.helper_person("a", &job).unwrap();
        assert!(people(&world).iter().any(|item| item.at == (x, y - 9)
            && matches!(item.key, SpriteKey::Person { look: l, pose: Pose::Type, .. } if l == look)));
    }
    assert_eq!(people(&world).len(), 6);

    s.helpers.reverse();
    s.helpers[0].agent = "explore".into();
    world.sync(&[s.clone()]);
    assert_eq!(names(&world, 0..3), had);
    // The one who is left keeps the desk while the others go.
    s.helpers.retain(|helper| helper.id == "1");
    let at = tag(&world, "1");
    world.sync(&[s]);
    advance(&mut world);
    assert_eq!(
        (tag(&world, "1"), names(&world, 1..2)),
        (at, had[1..2].to_vec())
    );
    assert_eq!(world.helper_person("a", "0"), None);
    assert_eq!(world.working_helpers("a"), 1);
    assert_eq!(looks(&world).len(), 5);
}

#[test]
fn five_tasks_take_the_five_teammates_from_wherever_they_are() {
    let mut s = session("a");
    let mut world = World::new(Characters::default());
    world.sync(&[s.clone()]);
    for _ in 0..137 {
        world.step(0.1);
    }
    s.helpers = helpers(5);
    world.sync(&[s]);
    for _ in 0..600 {
        world.step(0.1);
    }
    let all = sorted(world.characters().role_names.to_vec());
    assert_eq!(sorted(names(&world, 0..5)), all);
    assert_eq!(world.working_helpers("a"), 5);
    assert_eq!(screens(&world).into_iter().flatten().count(), 5);
    assert_eq!(looks(&world).len(), 5);
    assert!(annexes_drawn(&world).iter().all(|(_, frame)| *frame == 0));
}

#[test]
fn work_that_does_not_fit_brings_two_visitors_who_leave_after_it() {
    let mut s = session("a");
    let mut world = World::new(Characters::default());
    world.sync(&[s.clone()]);
    s.helpers = helpers(8);
    world.sync(&[s.clone()]);
    for _ in 0..600 {
        world.step(0.1);
    }
    assert_eq!(world.working_helpers("a"), 5);
    let here: std::collections::HashSet<_> = looks(&world).into_iter().collect();
    assert_eq!(here.len(), 7);
    let cast = world.characters();
    let visitors: Vec<_> = (here.iter())
        .filter(|look| !cast.roles.contains(look))
        .collect();
    assert_eq!(visitors.len(), 2);
    assert!(visitors.iter().all(|look| !cast.bosses.contains(look)));
    let who = names(&world, 0..7);
    assert_eq!(
        who.iter().collect::<std::collections::HashSet<_>>().len(),
        7
    );
    assert_eq!(world.helper_person("a", "7"), None);
    assert_eq!(tag(&world, "7"), None);

    // A visitor keeps the task it waited for, now at a desk.
    s.helpers.remove(0);
    world.sync(&[s.clone()]);
    advance(&mut world);
    assert_eq!(names(&world, 5..6), who[5..6]);
    assert_eq!(screens(&world).into_iter().flatten().count(), 5);
    assert_eq!(
        names(&world, 7..8),
        who[..1],
        "the free teammate comes before anyone else"
    );

    s.helpers.clear();
    world.sync(&[s]);
    assert_eq!(world.working_helpers("a"), 0);
    for _ in 0..900 {
        world.step(0.1);
        assert!(looks(&world).len() >= 5);
    }
    let here = looks(&world);
    assert_eq!(here.len(), 5);
    assert!(
        world
            .characters()
            .roles
            .iter()
            .all(|look| here.contains(look))
    );
}

#[test]
fn work_interrupts_whatever_a_teammate_does() {
    // At any moment of an idle office, walks included.
    for wait in (0..600).step_by(23) {
        let mut s = session("a");
        let mut world = World::new(Characters::default());
        world.sync(&[s.clone()]);
        for _ in 0..wait {
            world.step(0.1);
        }
        s.helpers = helpers(1);
        world.sync(&[s]);
        let seated = (0..200).any(|_| {
            world.step(0.1);
            screens(&world).into_iter().flatten().count() == 1
        });
        assert!(seated, "after {wait} steps");
    }
}

#[test]
fn between_tasks_people_use_everything_and_keep_their_distance() {
    use std::collections::{BTreeSet, HashMap, HashSet};
    let mut world = World::new(Characters::default());
    world.sync(&[session("a")]);
    let (mut coffee, mut printer, mut board) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    let mut poses = HashSet::new();
    let mut readers = HashMap::<_, usize>::new();
    let mut occupied = [0; 2];
    const STEPS: usize = 3000;
    for _ in 0..STEPS {
        world.step(0.1);
        for item in world.draw_list(None) {
            match item.key {
                SpriteKey::Prop { prop, .. } => match prop {
                    Prop::Coffee { frame } => _ = coffee.insert(frame),
                    Prop::Printer { frame } => _ = printer.insert(frame),
                    Prop::Whiteboard { drawing, step } => _ = board.insert((drawing, step)),
                    _ => {}
                },
                SpriteKey::Person { look, pose, .. } => {
                    poses.insert(pose);
                    if item.at == (-99, 96) && pose == Pose::Read {
                        *readers.entry(look).or_default() += 1;
                    }
                }
                _ => {}
            }
        }
        for (count, (_, frame)) in occupied.iter_mut().zip(annexes_drawn(&world)) {
            *count += usize::from(frame > 0);
        }
        // The boss sits apart; the others are never on top of each other.
        let at: Vec<_> = people(&world)
            .iter()
            .filter(|item| item.at != (2, 15))
            .map(|item| item.at)
            .collect();
        assert_eq!(at.len(), 5);
        for (i, a) in at.iter().enumerate() {
            for b in &at[i + 1..] {
                let (u, v) = ((a.0 - b.0) as f32 / 16., (a.1 - b.1) as f32 / 8.);
                assert!(u.hypot(v) / 2f32.sqrt() > 0.4, "{a:?} {b:?}");
            }
        }
    }
    assert_eq!(coffee, (0..=4).collect());
    assert_eq!(printer, (0..=4).collect());
    for drawing in 0..2 {
        assert!(
            (0..=6).all(|step| board.contains(&(drawing, step))),
            "{board:?}"
        );
    }
    for pose in [Pose::Walk, Pose::Drink, Pose::Read, Pose::Write, Pose::Type] {
        assert!(poses.contains(&pose), "{pose:?}");
    }
    assert!(readers.len() >= 3, "{readers:?}");
    for count in occupied {
        assert!(count * 10 > STEPS * 7, "{occupied:?}");
    }
}

#[test]
fn a_still_office_shows_the_end_of_every_change() {
    let mut s = session("a");
    s.helpers = helpers(5);
    let mut world = World::new(Characters::default());
    world.sync(&[s.clone()]);
    s.helpers.clear();
    world.sync(&[s.clone()]);
    world.settle_motion();
    assert!(!world.is_moving());
    assert_eq!(looks(&world).len(), 5);
    assert_eq!(screens(&world), vec![None; DESKS]);
    assert!(annexes_drawn(&world).iter().all(|(_, frame)| *frame > 0));
    let places: std::collections::HashSet<_> = people(&world).iter().map(|i| i.at).collect();
    assert_eq!(places.len(), 6);
    let still = world.draw_list(None);
    world.settle_motion();
    assert_eq!(world.draw_list(None), still);

    s.helpers = helpers(7);
    world.sync(&[s.clone()]);
    world.settle_motion();
    assert!(!world.is_moving());
    assert_eq!(screens(&world).into_iter().flatten().count(), 5);
    assert_eq!(looks(&world).len(), 7);
    s.helpers.clear();
    world.sync(&[s]);
    world.settle_motion();
    assert_eq!(looks(&world).len(), 5);
}

#[test]
fn a_click_on_either_annex_chooses_its_session_and_zoom_shows_them_whole() {
    let mut world = World::new(Characters::default());
    let sessions = ["a", "b", "c", "d"].map(session);
    world.sync(&sessions);
    for focus in [None, Some("a"), Some("d")] {
        let camera = world.place((1800., 900.), focus, 8);
        let shown = sessions
            .iter()
            .filter(|s| focus.is_none_or(|id| id == s.id));
        for s in shown {
            let (x, y) = world.sign(&s.id).unwrap();
            // Their middles and outer corners, from the office's back corner.
            for (tx, ty) in [(2, 9), (10, 5), (0, 11), (4, 11), (12, 3), (12, 7)] {
                let point = (
                    (x + (tx - ty) * 16 + camera.origin.0) as f32 * camera.scale as f32,
                    (y + 48 + (tx + ty) * 8 + camera.origin.1) as f32 * camera.scale as f32,
                );
                assert!((0. ..=1800.).contains(&point.0) && (0. ..=900.).contains(&point.1));
                assert_eq!(world.hit(&camera, point), Some(s.id.as_str()));
            }
        }
    }
}

/// Tasks that start, wait and end at any moment never leave anyone stuck.
#[test]
fn everyone_gets_to_work_however_tasks_come_and_go() {
    let mut s = session("a");
    let mut world = World::new(Characters::default());
    let mut random = 7u32;
    let mut next = 0;
    for round in 0..60 {
        for _ in 0..4 {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let pick = (random >> 16) as usize;
            if s.helpers.len() < 8 && pick % 5 < 3 {
                let mut helper = helpers(1).remove(0);
                helper.id = next.to_string();
                helper.queued = pick.is_multiple_of(7);
                next += 1;
                s.helpers.push(helper);
            } else if !s.helpers.is_empty() {
                let i = pick / 5 % s.helpers.len();
                if pick.is_multiple_of(2) {
                    s.helpers.remove(i);
                } else {
                    s.helpers[i].queued ^= true;
                }
            }
            world.sync(&[s.clone()]);
            for _ in 0..pick % 40 {
                world.step(0.1);
            }
        }
        let working = world.working_helpers("a");
        let done = (0..900).any(|_| {
            world.step(0.1);
            screens(&world).into_iter().flatten().count() == working
        });
        assert!(done, "round {round}: {working} working, {:?}", s.helpers);
        assert!((5..=7).contains(&looks(&world).len()));
    }
}
