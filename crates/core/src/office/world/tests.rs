use super::*;
use crate::office::{Pose, Prop, art};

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

fn advance(world: &mut World) {
    for _ in 0..100 {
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
    let count = cast.bosses.len();
    let mut sessions: Vec<_> = (0..count + 3).map(|i| session(&i.to_string())).collect();
    let mut world = World::new(cast);
    world.sync(&sessions);
    for (i, session) in sessions.iter().enumerate() {
        assert_eq!(world.boss(&session.id), Some(i % count));
    }
    sessions.remove(1);
    sessions.remove(0);
    sessions.push(session("new"));
    world.sync(&sessions);
    assert_eq!(world.boss("0"), None);
    let second_cycle = (count + 1).to_string();
    assert_eq!(world.boss(&second_cycle), Some(1));
    assert_eq!(world.boss("new"), Some(0));
    world.set_boss(&second_cycle, 6);
    world.set_boss(&second_cycle, usize::MAX);
    world.sync(&sessions);
    assert_eq!(world.boss(&second_cycle), Some(6));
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
    assert_eq!(people(&world).len(), 3);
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
fn later_helpers_walk_in_and_out_and_only_seated_helpers_light_screens() {
    let mut s = session("a");
    let mut world = World::new(Characters::default());
    world.sync(&[s.clone()]);
    s.helpers = helpers(1);
    world.sync(&[s.clone()]);
    assert!(world.is_moving());
    assert_eq!(tag(&world, "0"), Some((-56, 82)));
    assert_eq!(screens(&world), vec![None; DESKS]);
    world.step(0.1);
    assert_eq!(tag(&world, "0"), Some((-53, 81)));
    assert!(
        world
            .draw_list(None)
            .iter()
            .any(|i| i.key == SpriteKey::Shadow)
    );
    assert!(people(&world).iter().any(|item| matches!(
        item.key,
        SpriteKey::Person {
            pose: Pose::Walk,
            back: true,
            flip: false,
            ..
        }
    )));
    advance(&mut world);
    assert!(!world.is_moving());
    assert_eq!(tag(&world, "0"), Some((49, 51)));
    assert_eq!(screens(&world).into_iter().flatten().count(), 1);

    s.helpers.clear();
    world.sync(&[s]);
    assert!(world.is_moving());
    assert_eq!(screens(&world), vec![None; DESKS]);
    assert!(people(&world).iter().any(|item| matches!(
        item.key,
        SpriteKey::Person {
            pose: Pose::Walk,
            back: false,
            flip: true,
            ..
        }
    )));
    advance(&mut world);
    assert!(!world.is_moving());
    assert_eq!(tag(&world, "0"), None);
    assert_eq!(people(&world).len(), 1);
}

#[test]
fn walking_stays_on_the_side_lane_until_the_aisle_behind_the_desk() {
    let mut s = session("a");
    let mut world = World::new(Characters::default());
    world.sync(&[s.clone()]);
    s.helpers = helpers(1);
    world.sync(&[s]);
    for _ in 0..20 {
        let (px, py) = tag(&world, "0").unwrap();
        // Invert the projection; one pixel of rounding in both axes is enough.
        let x = (px as f32 / 16. + (py - 3) as f32 / 8.) / 2.;
        assert!((x - 3.2).abs() < 0.06, "walker left the lane at {x}");
        world.step(0.1);
    }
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
    assert_eq!(people(&world).len(), 1);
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

    let mut empty = session("new");
    a.sync(&[s.clone(), empty.clone()]);
    b.sync(&[s.clone(), empty.clone()]);
    for _ in 0..4 {
        b.step(0.1);
    }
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
    for (count, scale) in [(1, 8), (4, 4), (8, 2)] {
        let sessions: Vec<_> = (0..count).map(|i| session(&i.to_string())).collect();
        let mut world = World::new(Characters::default());
        world.sync(&sessions);
        let camera = world.place((2080., 1760.), None, 8);
        assert_eq!(camera.scale, scale, "{count} sessions");
        for s in &sessions {
            let (x, y) = world.sign(&s.id).unwrap();
            let x = x + camera.origin.0;
            let y = y + camera.origin.1 + WALL_HEIGHT as i32 + 4;
            assert!((x - 116) * scale as i32 >= 0);
            assert!((x + 132) * scale as i32 <= 2080);
            assert!((y - 48) * scale as i32 >= 0);
            assert!((y + 130) * scale as i32 <= 1760);
        }
    }
}

#[test]
fn uses_more_than_four_columns_when_they_make_the_offices_larger() {
    let mut world = World::new(Characters::default());
    let sessions: Vec<_> = (0..20).map(|i| session(&i.to_string())).collect();
    world.sync(&sessions);
    // A panorama: four columns fit at 1.
    assert_eq!(world.place((8000., 1000.), None, 8).scale, 2);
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
        let (x, y) = (x + camera.origin.0 + 8, y + camera.origin.1 + 89);
        world.scroll((512. - x as f32, 384. - y as f32));
        let camera = world.place(viewport, None, 8);
        let (x, y) = world.sign(&s.id).unwrap();
        let (x, y) = (x + camera.origin.0, y + camera.origin.1);
        assert!(x - 116 >= 0 && x + 132 <= 1024, "{} at {x}", s.id);
        assert!(y >= 0 && y + 178 <= 768, "{} at {y}", s.id);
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
    let camera = world.place((2080., 1760.), Some("d"), 7);
    let (x, y) = world.sign("d").unwrap();
    assert_eq!(camera.scale, 7);
    assert!(((x + camera.origin.0 + 8) * 7 - 1040).abs() <= 3);
    assert!(((y + camera.origin.1 + 89) * 7 - 880).abs() <= 4);
    let small = world.place((100., 100.), Some("d"), 8);
    let (x, y) = world.sign("d").unwrap();
    assert_eq!(small.scale, 1);
    assert_eq!(x + small.origin.0 + 8, 50);
    assert_eq!(y + small.origin.1 + 89, 50);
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
fn draws_rooms_then_rugs_and_places_people_between_the_correct_furniture() {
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
    assert!(items[2..4].iter().all(|i| {
        matches!(
            i.key,
            SpriteKey::Prop {
                prop: Prop::Rug,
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
