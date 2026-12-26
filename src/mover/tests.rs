use super::*;
use crate::RoomPresets;
use plugins::testing::Client;

const TICK: Duration = Duration::from_millis(220);

#[test]
fn toolbox_move_opens_multi_select_and_keeps_each_pick_until_preview() {
    let items = [lamp(1, 3, 4, 0.), lamp(2, 3, 5, 0.)];
    let mut c = room(&items);
    c.command(":build");
    c.open(RoomPresets::TOOLBOX).click("Move");
    let window = RoomPresets::MOVE_WINDOW;
    let story = c.open(window).story();
    assert!(
        story.contains("Filter by class") && !story.contains("button \"Multi-select\""),
        "{story}"
    );
    for f in &items {
        pick(&mut c, f);
    }
    assert_eq!(c.plugin().mover.selected.len(), 2);
    assert_eq!(c.plugin().mover.mode, Mode::Items);
    c.command(":build");
    c.open(RoomPresets::TOOLBOX).click("Move");
    assert_eq!(c.plugin().mover.selected.len(), 2);
    assert!(c.plugin().mover.ghosts.is_empty());
    assert!(c.open(window).shows("Adjust position"));
}

#[test]
fn quick_item_moves_only_after_the_button_and_standard_move_still_confirms() {
    for quick in [true, false] {
        let f = lamp(1, 3, 4, 0.);
        let mut c = room(std::slice::from_ref(&f));
        c.happens(map());
        preview(&mut c, &f, (4, 4), 0.);
        if quick {
            c.command(":quickmove");
            c.open(RoomPresets::MOVE_WINDOW).story();
        } else {
            start(&mut c);
        }
        pick(&mut c, &f);
        assert_eq!(
            c.plugin().mover.mode,
            if quick { Mode::Aim } else { Mode::Items }
        );
        assert!(c.click_tile((4, 4)).is_cancelled());
        assert_eq!(c.plugin().mover.mode, Mode::Adjust);
        assert!(!c.did(|| f.move_to((4, 4))));
        c.open(RoomPresets::MOVE_WINDOW).click("Move here");
        assert_eq!(c.question().is_none(), quick);
        if !quick {
            c.say_yes();
        }
        c.wait(TICK);
        assert!(c.did(|| f.move_to((4, 4))));
    }
}

#[test]
fn quick_area_confirms_groups_and_pins_after_both_corners() {
    let items = [lamp(1, 3, 4, 0.), lamp(2, 3, 5, 0.)];
    let mut c = room(&items);
    c.happens(map());
    preview(&mut c, &items[0], (4, 4), 0.);
    preview(&mut c, &items[1], (4, 5), 0.);
    c.command(":quickmove");
    c.open(RoomPresets::MOVE_WINDOW).click("Area");
    c.open(RoomPresets::MOVE_WINDOW).story();
    c.click_tile((3, 4));
    assert!(matches!(c.plugin().mover.mode, Mode::Area(Some(_))));
    c.click_tile((3, 5));
    assert_eq!(c.plugin().mover.mode, Mode::Aim);
    c.click_tile((4, 4));
    c.open(RoomPresets::MOVE_WINDOW).click("Move here");
    assert!(c.question().is_some());
    assert!(!c.did(|| items[0].move_to((4, 4))));
}

fn lamp(id: i32, x: i32, y: i32, z: f32) -> Furni {
    Furni {
        id: id.into(),
        tile: Some((x, y).into()),
        owner_id: 42,
        height: z,
        class: FurniClass {
            code: "lamp".into(),
            width: 1,
            length: 1,
            ..Default::default()
        },
        direction: Direction::North,
        ..Default::default()
    }
}
fn helper() -> Furni {
    let mut f = lamp(88, 1, 1, 0.);
    f.class.code = "tile_stackmagic".into();
    f
}
fn room(items: &[Furni]) -> Client<RoomPresets> {
    let mut c = Client::with(RoomPresets::default());
    c.room_is_mine();
    c.change_room(|r| {
        r.width = 16;
        r.length = 16;
        r.door = None
    });
    c.when(
        || Me.about(),
        Some(Myself {
            id: 42,
            ..Default::default()
        }),
    );
    c.when(|| Camera.is_mirrored(), false);
    c.when(|| Camera.zoom(), Zoom::Normal);
    c.when(|| Furniture.all(), items.to_vec());
    for f in items {
        c.when(|| Furniture.with_id(f.id), Some(f.clone()));
        c.when(
            || Furniture.shape(&f.class.code),
            Some(FurniShape {
                height: 1.,
                directions: vec![Direction::North],
            }),
        );
    }
    c
}
fn sel(items: &[Furni]) -> Selection {
    items.iter().map(|f| (f.id, f.clone())).collect()
}
fn pick(c: &mut Client<RoomPresets>, f: &Furni) {
    assert!(
        c.happens(Click::new(
            Target::Furni(f.clone()),
            f.tile,
            Held::default()
        ))
        .is_cancelled()
    );
}
fn start(c: &mut Client<RoomPresets>) {
    c.command(":move");
    assert!(c.open(RoomPresets::MOVE_WINDOW).shows("Multi-select"));
}
fn preview(c: &mut Client<RoomPresets>, f: &Furni, t: (i32, i32), height: f32) {
    let ghost = f
        .class
        .ghost(t)
        .direction(f.direction)
        .state(f.state)
        .height(height)
        .opacity(78)
        .outline(CYAN);
    c.when(|| ghost.show(), GhostId(f.id.number as u32 + 100));
}
fn map() -> PacketIn {
    let mut body = [16u32.to_be_bytes(), 256u32.to_be_bytes()].concat();
    body.resize(8 + 512, 0);
    PacketIn::new(Incoming::HeightMap, body)
}
fn block(x: u8, y: u8) -> PacketIn {
    PacketIn::new(Incoming::HeightMapUpdate, vec![1, x, y, 0x40, 0])
}
#[test]
fn tracks_blocked_and_void_until_leaving_or_invalid_update() {
    let mut t = Terrain::default();
    let mut p = map();
    p.body[8..10].copy_from_slice(&0xffffu16.to_be_bytes());
    t.receive(&p);
    assert_eq!(t.blocked((0, 0).into()), Some(true));
    assert_eq!(t.blocked((2, 3).into()), Some(false));
    t.receive(&block(2, 3));
    assert_eq!(t.blocked((2, 3).into()), Some(true));
    assert_eq!(t.blocked((3, 2).into()), Some(false));
    assert_eq!(t.blocked((-1, 0).into()), None);
    t.receive(&PacketIn::new(Incoming::HeightMapUpdate, vec![1, 0]));
    assert!(!t.known());
    p.body.pop();
    t.receive(&p);
    assert!(!t.known());
}
#[test]
fn natural_stack_moves_bottom_first_and_flatten_marks_the_top_red() {
    let items = [lamp(1, 3, 4, 3.), lamp(2, 3, 4, 2.)];
    let mut c = room(&items);
    c.when(|| Room.height((4, 4)), Some(1.5));
    let calc = |flat| {
        plan::build(
            &sel(&items),
            &items,
            Offset {
                x: 1,
                flat,
                ..Default::default()
            },
            None,
            &Terrain::default(),
            None,
        )
        .unwrap()
    };
    let p = calc(false);
    assert_eq!(
        p.moves
            .iter()
            .map(|s| (s.id.number, s.height))
            .collect::<Vec<_>>(),
        vec![(2, 1.5), (1, 2.5)]
    );
    let p = calc(true);
    assert_eq!(p.moves.len(), 1);
    assert!(p.blocked.contains_key(&items[0].id));
}
#[test]
fn checks_rotated_footprint_for_blocked_tiles_steps_doors_and_void() {
    let mut f = lamp(1, 3, 4, 0.);
    f.class.width = 2;
    f.direction = Direction::East;
    let items = [f];
    let mut c = room(&items);
    let at = Tile::from((4, 5));
    let calc = |t: &Terrain, d| {
        plan::build(
            &sel(&items),
            &items,
            Offset {
                x: 1,
                ..Default::default()
            },
            None,
            t,
            d,
        )
        .unwrap()
        .blocked
        .len()
    };
    let mut t = Terrain::default();
    t.receive(&map());
    assert_eq!(calc(&t, None), 0);
    assert_eq!(calc(&t, Some(at)), 1);
    t.receive(&block(4, 5));
    assert_eq!(calc(&t, None), 1);
    t.receive(&map());
    c.when(|| Room.height(at), Some(0.25));
    assert_eq!(calc(&t, None), 1);
    c.when(|| Room.height(at), Some(0.));
    c.when(|| Room.floor_height(at), None);
    assert_eq!(calc(&t, None), 1);
}
#[test]
fn leading_edge_moves_first_and_a_blocked_front_stops_the_row() {
    let items = [lamp(1, 3, 4, 0.), lamp(2, 4, 4, 0.)];
    let _c = room(&items);
    let mut t = Terrain::default();
    t.receive(&map());
    let calc = |t: &Terrain| {
        plan::build(
            &sel(&items),
            &items,
            Offset {
                x: 1,
                ..Default::default()
            },
            None,
            t,
            None,
        )
        .unwrap()
    };
    assert_eq!(
        calc(&t)
            .moves
            .iter()
            .map(|s| s.id.number)
            .collect::<Vec<_>>(),
        vec![2, 1]
    );
    t.receive(&block(5, 4));
    assert_eq!(calc(&t).blocked.len(), 2);
}
#[test]
fn stacker_adjusts_and_flattens_without_moving_onto_its_home() {
    let items = [lamp(1, 3, 4, 2.5), lamp(2, 3, 4, 5.)];
    let _c = room(&items);
    let calc = |x, y, flat, cm| {
        plan::build(
            &sel(&items),
            &items,
            Offset {
                x,
                y,
                flat,
                cm,
                stack: true,
            },
            Some(&helper()),
            &Terrain::default(),
            None,
        )
        .unwrap()
    };
    assert_eq!(
        calc(0, 0, false, 25)
            .moves
            .iter()
            .map(|s| s.height)
            .collect::<Vec<_>>(),
        vec![2.75, 5.25]
    );
    assert!(calc(1, 0, true, 25).moves.iter().all(|s| s.height == 2.75));
    assert_eq!(calc(-2, -3, true, 25).blocked.len(), 2);
    assert_eq!(calc(1, 0, false, -300).blocked.len(), 1);
}
#[test]
fn red_originals_have_no_ghost_and_only_confirmed_ready_ids_move() {
    let a = lamp(1, 3, 4, 0.);
    let b = lamp(2, 3, 5, 0.);
    let mut c = room(&[a.clone(), b.clone()]);
    c.happens(map());
    c.happens(block(4, 5));
    preview(&mut c, &a, (4, 4), 0.);
    start(&mut c);
    pick(&mut c, &a);
    pick(&mut c, &b);
    c.open(RoomPresets::MOVE_WINDOW)
        .click("Adjust position")
        .slide("X", 1);
    let m = &c.plugin().mover;
    assert_eq!(m.ghosts.len(), 1);
    assert_eq!(m.paints[&a.id], Paint::new().hide());
    assert_eq!(
        m.paints[&b.id],
        Paint::new()
            .show()
            .tint(Color::rgb(255, 100, 100))
            .outline(RED)
    );
    assert!(!m.ghosts.contains_key(&b.id));
    c.open(RoomPresets::MOVE_WINDOW).click("Move here");
    assert!(c.question().is_some());
    assert!(!c.did(|| a.move_to((4, 4))));
    c.say_yes();
    c.wait(TICK);
    assert!(c.did(|| a.move_to((4, 4))));
    assert!(c.did(|| GhostId(101).remove()));
    c.when(|| Furniture.with_id(a.id), Some(lamp(1, 4, 4, 0.)));
    c.wait(TICK);
    assert!(!c.plugin().mover.running());
    assert!(!c.did(|| b.move_to((4, 5))));
}
#[test]
fn rectangle_and_axis_follow_are_local_and_escape_restores_the_originals() {
    let items = [lamp(1, 3, 4, 0.), lamp(2, 3, 5, 0.), lamp(3, 3, 6, 0.)];
    let mut c = room(&items);
    preview(&mut c, &items[0], (4, 4), 0.);
    preview(&mut c, &items[1], (4, 5), 0.);
    start(&mut c);
    c.open(RoomPresets::MOVE_WINDOW).click("Area");
    assert!(c.click_tile((3, 5)).is_cancelled());
    assert!(c.click_tile((3, 4)).is_cancelled());
    assert_eq!(c.plugin().mover.selected.len(), 2);
    c.open(RoomPresets::MOVE_WINDOW).click("Adjust position");
    c.click_tile((3, 4));
    c.click_tile((5, 4));
    c.when(|| Pointer.tile(), Some((6, 7).into()));
    c.wait(TICK);
    let o = c.plugin().mover.offset;
    assert_eq!((o.x, o.y), (1, 0));
    c.click_tile((6, 7));
    assert_eq!(c.plugin().mover.mode, Mode::Adjust);
    c.press(Key::Escape);
    assert!(c.plugin().mover.paints.is_empty());
    assert!(c.did(|| GhostId(101).remove()) && c.did(|| GhostId(102).remove()));
    assert!(!c.did(|| items[0].move_to((4, 4))));
}
#[test]
fn changing_z_and_flatten_updates_the_same_ghost_and_switching_to_copy_cleans_it() {
    let items = [lamp(1, 3, 4, 2.), lamp(2, 3, 4, 3.), helper()];
    let mut c = room(&items);
    for f in &items[..2] {
        preview(&mut c, f, (3, 4), f.height + 0.5);
    }
    start(&mut c);
    c.open(RoomPresets::MOVE_WINDOW).click("Stack");
    c.click_tile((3, 4));
    c.open(RoomPresets::MOVE_WINDOW)
        .click("Adjust position")
        .toggle("Use stacker")
        .slide("Z", 0.5);
    assert_eq!(c.plugin().mover.ghosts.len(), 2);
    c.open(RoomPresets::MOVE_WINDOW).toggle("Flatten");
    let m = &c.plugin().mover;
    assert_eq!(m.helper.as_ref().unwrap().id, items[2].id);
    assert!(m.plan.moves.iter().all(|s| s.height == 2.5));
    assert_eq!(m.ghosts[&items[1].id].0, GhostId(102));
    c.command(":copy");
    assert!(c.is_open(RoomPresets::PANEL));
    assert!(!c.is_open(RoomPresets::MOVE_WINDOW));
    assert!(c.plugin().mover.paints.is_empty());
    assert!(c.did(|| GhostId(102).remove()));
}
#[test]
fn runner_waits_for_confirmation_then_returns_the_helper() {
    let f = lamp(1, 3, 4, 0.);
    let mut h = helper();
    let mut c = room(&[f.clone(), h.clone()]);
    let mut run = Run::new(1, Some(&h)).unwrap();
    let selected = sel(&[f]);
    let steps = [plan::Step {
        id: 1.into(),
        tile: (5, 4).into(),
        height: 1.,
    }];
    let t = Terrain::default();
    let tick = |r: &mut Run| r.tick(&selected, &steps, &t);
    assert!(tick(&mut run).is_none());
    assert!(c.did(|| h.move_to((5, 4))));
    h.tile = Some((5, 4).into());
    c.when(|| Furniture.with_id(h.id), Some(h.clone()));
    assert!(tick(&mut run).is_none());
    assert!(!c.did(|| Furniture.move_to(1.into(), (5, 4), Direction::North)));
    h.height = 1.;
    c.when(|| Furniture.with_id(h.id), Some(h.clone()));
    c.when(|| Room.height((5, 4)), Some(1.));
    assert!(tick(&mut run).is_none());
    assert!(c.did(|| Furniture.move_to(1.into(), (5, 4), Direction::North)));
    c.when(|| Furniture.with_id(1.into()), Some(lamp(1, 5, 4, 1.)));
    assert!(tick(&mut run).is_none());
    assert!(c.did(|| h.move_to((1, 1))));
    c.when(|| Furniture.with_id(h.id), Some(helper()));
    assert_eq!(tick(&mut run).unwrap(), "Moved 1 of 1.");
}
#[test]
fn rejection_stops_remaining_moves() {
    let items = [lamp(1, 3, 4, 0.), lamp(2, 3, 5, 0.)];
    let mut c = room(&items);
    let selected = sel(&items);
    let t = Terrain::default();
    let steps = plan::build(
        &selected,
        &items,
        Offset {
            x: 1,
            ..Default::default()
        },
        None,
        &t,
        None,
    )
    .unwrap()
    .moves;
    let mut run = Run::new(2, None).unwrap();
    run.tick(&selected, &steps, &t);
    c.wait(Duration::from_secs(7));
    assert!(
        run.tick(&selected, &steps, &t)
            .unwrap()
            .contains("wasn't confirmed")
    );
    assert!(!c.did(|| items[1].move_to((4, 5))));
}

#[test]
fn closing_the_panel_restores_hidden_items_without_sending_a_move() {
    let f = lamp(7, 3, 4, 0.);
    let mut c = room(std::slice::from_ref(&f));
    preview(&mut c, &f, (4, 4), 0.);
    start(&mut c);
    pick(&mut c, &f);
    c.open(RoomPresets::MOVE_WINDOW)
        .click("Adjust position")
        .slide("X", 1);
    c.close(RoomPresets::MOVE_WINDOW);
    c.wait(Duration::from_secs(3));
    assert!(c.did(|| GhostId(107).remove()));
    assert!(c.plugin().mover.paints.is_empty());
    assert!(!c.plugin().mover.capturing());
    assert!(!c.did(|| f.move_to((4, 4))));
}

#[test]
fn stale_preview_cannot_commit_a_new_landing_height() {
    let f = lamp(7, 3, 4, 0.);
    let mut c = room(std::slice::from_ref(&f));
    preview(&mut c, &f, (4, 4), 0.);
    start(&mut c);
    pick(&mut c, &f);
    c.open(RoomPresets::MOVE_WINDOW)
        .click("Adjust position")
        .slide("X", 1)
        .click("Move here");
    c.when(|| Room.height((4, 4)), Some(1.));
    c.say_yes();
    c.wait(TICK);
    assert!(!c.plugin().mover.running());
    assert_eq!(c.plugin().mover.plan.moves[0].height, 1.);
    assert!(!c.did(|| f.move_to((4, 4))));
}

#[test]
fn movement_bounds_selection_by_overlay_capacity_and_excludes_walls() {
    let mut items: Vec<_> = (1..=301).map(|id| lamp(id, 3, 4, 0.)).collect();
    let mut wall = lamp(302, 3, 4, 0.);
    wall.id.on_wall = true;
    items.push(wall);
    let mut c = room(&items);
    start(&mut c);
    c.open(RoomPresets::MOVE_WINDOW).click("Stack");
    c.click_tile((3, 4));
    assert!(c.plugin().mover.selected.is_empty());
    items.remove(300);
    c.when(|| Furniture.all(), items);
    c.click_tile((3, 4));
    assert_eq!(c.plugin().mover.selected.len(), 300);
    assert!(c.plugin().mover.selected.keys().all(|id| !id.on_wall));
}

#[test]
fn toggling_the_stacker_replaces_red_with_a_ghost_and_back() {
    let f = lamp(7, 3, 4, 0.);
    let mut c = room(&[f.clone(), helper()]);
    c.happens(map());
    c.happens(block(4, 4));
    preview(&mut c, &f, (4, 4), 0.);
    start(&mut c);
    pick(&mut c, &f);
    c.open(RoomPresets::MOVE_WINDOW)
        .click("Adjust position")
        .slide("X", 1);
    assert!(c.plugin().mover.plan.blocked.contains_key(&f.id));
    c.open(RoomPresets::MOVE_WINDOW).toggle("Use stacker");
    assert_eq!(c.plugin().mover.ghosts.len(), 1);
    assert_eq!(c.plugin().mover.paints[&f.id], Paint::new().hide());
    c.open(RoomPresets::MOVE_WINDOW).toggle("Use stacker");
    assert!(c.did(|| GhostId(107).remove()));
    assert!(c.plugin().mover.plan.blocked.contains_key(&f.id));
    assert!(!c.did(|| helper().move_to((4, 4))));
}

#[test]
fn wide_item_gets_full_coverage_even_when_the_anchor_is_occupied() {
    let mut h = helper();
    h.class.code = "tile_stackmagic1".into();
    h.class.width = 2;
    let c = room(&[lamp(1, 4, 4, 0.), h.clone()]);
    let mut tile = placement::Helper::new(&h).unwrap();
    assert!(
        !tile
            .prepare_for(Duration::ZERO, (4, 4).into(), 1., (2, 1))
            .unwrap()
    );
    assert!(c.did(|| h.move_to((4, 4))));
}

#[test]
fn toolbox_opens_independent_windows_and_preserves_a_copy_name() {
    let mut c = room(&[]);
    c.when(|| Wired.can_edit(), true);
    c.command(":build");
    assert!(c.is_open(RoomPresets::TOOLBOX));
    assert!(!c.is_open(RoomPresets::PANEL));
    assert!(!c.is_open(RoomPresets::MOVE_WINDOW));
    c.open(RoomPresets::TOOLBOX).click("Copy");
    assert!(c.is_open(RoomPresets::PANEL));
    assert!(!c.is_open(RoomPresets::TOOLBOX));
    c.open(RoomPresets::PANEL)
        .write("Save name", "Lobby")
        .click("Select area")
        .click("All tools");
    assert!(c.plugin().picker.is_some());
    c.open(RoomPresets::TOOLBOX).click("Move");
    assert!(c.is_open(RoomPresets::MOVE_WINDOW));
    assert!(!c.is_open(RoomPresets::PANEL));
    assert!(c.plugin().picker.is_none());
    assert!(!c.open(RoomPresets::MOVE_WINDOW).shows("Save name"));
    c.open(RoomPresets::MOVE_WINDOW).click("All tools");
    c.open(RoomPresets::TOOLBOX).click("Paste");
    assert!(!c.is_open(RoomPresets::MOVE_WINDOW));
    assert!(!c.plugin().mover.capturing());
    assert!(c.open(RoomPresets::PANEL).shows("Your saves"));
    c.command(":copy");
    assert!(c.open(RoomPresets::PANEL).shows("Save name"));
    assert_eq!(c.plugin().label, "Lobby");
    assert!(!c.open(RoomPresets::PANEL).shows("Multi-select"));
}

#[test]
fn opening_the_toolbox_does_not_cancel_a_move_preview_but_switching_tools_does() {
    let f = lamp(7, 3, 4, 0.);
    let mut c = room(std::slice::from_ref(&f));
    preview(&mut c, &f, (4, 4), 0.);
    start(&mut c);
    pick(&mut c, &f);
    c.open(RoomPresets::MOVE_WINDOW)
        .click("Adjust position")
        .slide("X", 1);
    c.command(":build");
    c.wait(Duration::from_secs(3));
    assert!(c.is_open(RoomPresets::TOOLBOX));
    assert_eq!(c.plugin().mover.ghosts.len(), 1);
    assert!(!c.did(|| GhostId(107).remove()));
    c.command(":paste");
    assert!(c.did(|| GhostId(107).remove()));
    assert!(c.open(RoomPresets::PANEL).shows("Your saves"));
    assert!(!c.is_open(RoomPresets::MOVE_WINDOW));
    assert!(!c.is_open(RoomPresets::TOOLBOX));
    assert!(!c.did(|| f.move_to((4, 4))));
}

#[test]
fn confirmed_move_keeps_the_mover_in_charge_until_completion() {
    let f = lamp(7, 3, 4, 0.);
    let mut c = room(std::slice::from_ref(&f));
    preview(&mut c, &f, (4, 4), 0.);
    start(&mut c);
    pick(&mut c, &f);
    c.open(RoomPresets::MOVE_WINDOW)
        .click("Adjust position")
        .slide("X", 1)
        .click("Move here");
    c.say_yes();
    c.command(":build");
    assert!(c.open(RoomPresets::TOOLBOX).shows("View move"));
    c.close(RoomPresets::MOVE_WINDOW);
    c.command(":paste");
    c.command(":copy");
    assert!(!c.is_open(RoomPresets::PANEL));
    assert!(c.is_open(RoomPresets::MOVE_WINDOW));
    assert!(c.plugin().mover.running());
    c.wait(TICK);
    c.when(|| Furniture.with_id(f.id), Some(lamp(7, 4, 4, 0.)));
    c.wait(TICK);
    c.command(":copy");
    assert!(c.open(RoomPresets::PANEL).shows("Save name"));
}

#[test]
fn switching_tools_during_copy_reopens_progress() {
    let mut c = room(&[lamp(7, 3, 4, 0.)]);
    c.when(|| Wired.can_edit(), true);
    c.command(":copyall");
    c.command(":move");
    assert!(c.is_open(RoomPresets::PANEL));
    assert!(!c.is_open(RoomPresets::MOVE_WINDOW));
    assert!(c.plugin().snapshot.is_some());
    c.command(":build");
    c.open(RoomPresets::TOOLBOX).click("View copy");
    assert!(!c.is_open(RoomPresets::TOOLBOX));
    assert!(c.open(RoomPresets::PANEL).shows("Cancel copy"));
}

// Image offsets reported by the SDK are relative to the live stack at
// the anchor, with the bottom of the image four pixels above the anchor.
fn key(c: &mut Client<RoomPresets>, file: &str) -> (Tile, i32, i32) {
    use plugins::overlay::{Anchor, Drawing};
    c.drawn()
        .into_iter()
        .find_map(|m| match (m.at, m.drawing) {
            (Anchor::Tile(tile), Drawing::Image(img)) if img.file() == file => {
                Some((tile, m.right, m.down - 18))
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("Missing {file}"))
}

#[test]
fn adjust_follows_pointer_immediately_until_pinned_and_does_not_move_real_items() {
    let items = [lamp(1, 3, 4, 0.), lamp(2, 4, 4, 0.)];
    let mut c = room(&items);
    preview(&mut c, &items[0], (7, 6), 0.);
    preview(&mut c, &items[1], (8, 6), 0.);
    start(&mut c);
    for f in &items {
        pick(&mut c, f);
    }
    c.when(|| Pointer.tile(), Some((7, 6).into()));
    c.open(RoomPresets::MOVE_WINDOW).click("Adjust position");
    c.wait(TICK);
    assert_eq!(c.plugin().mover.mode, Mode::Aim);
    assert_eq!(c.plugin().mover.ghosts.len(), 2);
    assert_eq!(c.plugin().mover.offset.x, 4);
    assert_eq!(c.plugin().mover.offset.y, 2);
    assert!(c.click_tile((7, 6)).is_cancelled());
    c.when(|| Pointer.tile(), Some((10, 7).into()));
    c.wait(TICK);
    assert_eq!(c.plugin().mover.offset.x, 4);
    assert_eq!(key(&mut c, "key-x.png").0, Tile::from((7, 6)));
    c.open(RoomPresets::MOVE_WINDOW).click("Pick destination");
    c.wait(TICK);
    assert_eq!(c.plugin().mover.offset.x, 7);
    c.open(RoomPresets::MOVE_WINDOW).click("Pin preview");
    assert_eq!(c.plugin().mover.mode, Mode::Adjust);
    assert!(!c.done().iter().any(|a| a.contains("Furniture.move_to")));
}

#[test]
fn raised_buttons_share_the_selected_plane_at_all_zoom_levels_without_painting_the_controls() {
    use plugins::overlay::Drawing;
    let f = lamp(11, 10, 10, 7.5);
    let mut c = room(std::slice::from_ref(&f));
    c.when(|| Room.height((10, 10)), Some(9.));
    c.when(|| Room.height((12, 10)), Some(9.));
    c.when(|| Room.height((10, 12)), Some(0.));
    start(&mut c);
    pick(&mut c, &f);
    c.open(RoomPresets::MOVE_WINDOW)
        .click("Adjust position")
        .toggle("Use stacker");
    for (zoom, pixels) in [
        (Zoom::Half, 16),
        (Zoom::Normal, 32),
        (Zoom::Double, 64),
        (Zoom::Four, 128),
        (Zoom::Eight, 256),
        (Zoom::Sixteen, 512),
    ] {
        c.when(|| Camera.zoom(), zoom);
        for mirrored in [true, false] {
            c.when(|| Camera.is_mirrored(), mirrored);
            let u = if mirrored { -pixels } else { pixels };
            let base = u * 3 / 2;
            let unit = if pixels == 512 { u / 2 } else { u };
            let at = Tile::from((10, 10));
            assert_eq!(key(&mut c, "key-x.png"), (at, 2 * unit, base + unit));
            assert_eq!(key(&mut c, "key-y.png"), (at, -2 * unit, base + unit));
            assert_eq!(key(&mut c, "key-z.png"), (at, 0, base - 2 * unit));
            let marks = c.drawn();
            assert!(marks.len() < 300);
            assert!(
                marks
                    .iter()
                    .all(|m| !matches!(m.drawing, Drawing::Line { .. }))
            );
        }
    }
}

#[test]
fn elevated_y_button_grabs_the_floor_behind_it_and_tracks_one_axis_on_steps() {
    let f = lamp(11, 9, 9, 4.);
    let mut c = room(std::slice::from_ref(&f));
    c.when(|| Room.height((9, 9)), Some(5.));
    preview(&mut c, &f, (9, 10), 4.);
    start(&mut c);
    pick(&mut c, &f);
    c.open(RoomPresets::MOVE_WINDOW)
        .click("Adjust position")
        .toggle("Use stacker");
    // The projected Y control is (9,11,4), seen over (5,7,0).
    c.click_tile((5, 7));
    assert!(matches!(c.plugin().mover.mode, Mode::Axis(1, ..)));
    assert_eq!(key(&mut c, "key-y-down.png").0, Tile::from((9, 9)));
    c.when(|| Room.floor_height((6, 9)), Some(1.));
    c.when(|| Pointer.tile(), Some((6, 9).into()));
    c.wait(TICK);
    assert_eq!(c.plugin().mover.offset.x, 0);
    assert_eq!(c.plugin().mover.offset.y, 1);
    c.click_tile((6, 9));
    assert_eq!(c.plugin().mover.mode, Mode::Adjust);
    assert_eq!(key(&mut c, "key-y.png"), (Tile::from((9, 10)), -64, -96));
}

#[test]
fn z_adjustments_follow_ghost_height_instead_of_the_live_stack() {
    let f = lamp(11, 8, 8, 1.);
    let mut c = room(std::slice::from_ref(&f));
    c.when(|| Room.height((8, 8)), Some(4.));
    preview(&mut c, &f, (8, 8), 3.25);
    start(&mut c);
    pick(&mut c, &f);
    c.open(RoomPresets::MOVE_WINDOW)
        .click("Adjust position")
        .toggle("Use stacker")
        .slide("Z", 2.25);
    assert_eq!(key(&mut c, "key-x.png").2, 56);
    assert_eq!(key(&mut c, "key-y.png").2, 56);
    assert_eq!(key(&mut c, "key-z.png").2, -40);
    c.click_tile((3, 3));
    assert!(matches!(c.plugin().mover.mode, Mode::Axis(2, ..)));
    assert_eq!(key(&mut c, "key-z-down.png").2, -40);
    c.click_tile((2, 2));
    assert_eq!(c.plugin().mover.offset.cm, 325);
    assert_eq!(key(&mut c, "key-z.png").2, -72);
}

#[test]
fn signed_offsets_accept_centimetres_and_sync_with_arrow_keys() {
    let f = lamp(4, 5, 6, 1.);
    let mut c = room(&[f.clone(), helper()]);
    preview(&mut c, &f, (5, 6), 1.01);
    start(&mut c);
    pick(&mut c, &f);
    c.open(RoomPresets::MOVE_WINDOW)
        .click("Adjust position")
        .toggle("Use stacker")
        .click("+");
    assert_eq!(c.plugin().mover.offset.cm, 1);
    assert_eq!(c.plugin().mover.plan.moves[0].height, 1.01);
    c.open(RoomPresets::MOVE_WINDOW)
        .write("Z offset", "-0,01")
        .write("X offset", "-2")
        .write("Y offset", "+3");
    let step = &c.plugin().mover.plan.moves[0];
    assert_eq!(step.tile, Tile::from((3, 9)));
    assert_eq!(step.height, 0.99);
    c.open(RoomPresets::MOVE_WINDOW).click("-");
    assert_eq!(c.plugin().mover.offset.cm, -2);
    c.press(Key::Right);
    c.press(Key::Up);
    c.press(Key::PageUp);
    let offset = c.plugin().mover.offset;
    assert_eq!((offset.x, offset.y, offset.cm), (-1, 2, -1));
    c.press(Key::PageDown);
    c.press(Key::Left);
    c.press(Key::Down);
    let offset = c.plugin().mover.offset;
    assert_eq!((offset.x, offset.y, offset.cm), (-2, 3, -2));
    assert!(!c.done().iter().any(|a| a.contains("Furniture.move_to")));
}

#[test]
fn typing_invalid_or_partial_offsets_never_commits_a_stale_move() {
    let f = lamp(4, 5, 6, 1.);
    let mut c = room(&[f.clone(), helper()]);
    preview(&mut c, &f, (5, 6), 1.75);
    start(&mut c);
    pick(&mut c, &f);
    c.open(RoomPresets::MOVE_WINDOW)
        .click("Adjust position")
        .toggle("Use stacker")
        .write("Z offset", ".75");
    for invalid in ["-", "0.001", "0e1", "80.01", "12..1", "-81"] {
        c.open(RoomPresets::MOVE_WINDOW).write("Z offset", invalid);
        assert!(c.open(RoomPresets::MOVE_WINDOW).shows("Z accepts"));
        assert_eq!(c.plugin().mover.offset.cm, 75);
    }
    c.open(RoomPresets::MOVE_WINDOW)
        .write("Z offset", "1.04")
        .write("X offset", "2.5");
    assert!(c.open(RoomPresets::MOVE_WINDOW).shows("whole number"));
    c.open(RoomPresets::MOVE_WINDOW).write("X offset", "2");
    assert_eq!(c.plugin().mover.offset.cm, 104);
    assert_eq!(c.plugin().mover.offset.x, 2);
    assert!(!c.plugin().mover.running());
    assert!(c.question().is_none());
}

#[test]
fn z_only_move_waits_for_the_actual_one_centimetre_room_update() {
    let f = lamp(4, 5, 6, 1.);
    let mut c = room(std::slice::from_ref(&f));
    let selected = sel(&[f]);
    let steps = [plan::Step {
        id: 4.into(),
        tile: (5, 6).into(),
        height: 1.01,
    }];
    let mut r = Run::new(1, None).unwrap();
    let t = Terrain::default();
    assert!(r.tick(&selected, &steps, &t).is_none());
    assert!(r.tick(&selected, &steps, &t).is_none());
    assert_eq!(r.done, 0);
    c.when(|| Furniture.with_id(4.into()), Some(lamp(4, 5, 6, 1.01)));
    assert!(r.tick(&selected, &steps, &t).is_some());
    assert_eq!(r.done, 1);
}

fn painted(c: &mut Client<RoomPresets>) -> BTreeMap<Tile, Color> {
    use plugins::overlay::{Anchor, Drawing};
    c.drawn()
        .into_iter()
        .filter_map(|m| match (m.at, m.drawing) {
            (Anchor::Tile(t), Drawing::Tile { color }) => Some((t, color)),
            _ => None,
        })
        .collect()
}

#[test]
fn marks_only_the_original_rotated_footprint_and_cleans_on_escape() {
    let mut f = lamp(7, 3, 4, 0.);
    f.direction = Direction::East;
    f.class.width = 2;
    let mut c = room(std::slice::from_ref(&f));
    preview(&mut c, &f, (6, 4), 0.);
    start(&mut c);
    pick(&mut c, &f);
    c.open(RoomPresets::MOVE_WINDOW)
        .click("Adjust position")
        .write("X offset", "3");
    let tiles = painted(&mut c);
    assert_eq!(
        tiles.keys().copied().collect::<Vec<_>>(),
        vec![Tile::from((3, 4)), Tile::from((3, 5))]
    );
    assert!(tiles.values().all(|v| *v == Color::rgb(183, 132, 255)));
    c.press(Key::Escape);
    assert!(painted(&mut c).is_empty());
}

#[test]
fn ghost_overflow_marks_destinations_and_keeps_source_tiles_at_max_zoom() {
    let items: Vec<_> = (0..300)
        .map(|id| lamp(id + 1, 3 + id % 15, 4 + id / 15, 0.))
        .collect();
    let mut c = room(&items);
    c.change_room(|r| {
        r.width = 44;
        r.length = 32;
    });
    c.when(|| Camera.zoom(), Zoom::Sixteen);
    for f in &items {
        let p = f.tile.unwrap();
        preview(&mut c, f, (p.x + 16, p.y), 0.);
    }
    start(&mut c);
    c.open(RoomPresets::MOVE_WINDOW).click("Area");
    c.click_tile((3, 4));
    c.click_tile((17, 23));
    assert_eq!(c.plugin().mover.selected.len(), 300);
    c.open(RoomPresets::MOVE_WINDOW)
        .click("Adjust position")
        .toggle("Use stacker")
        .write("X offset", "16");
    assert_eq!(c.plugin().mover.plan.moves.len(), 300);
    assert_eq!(c.plugin().mover.ghosts.len(), 200);
    let tiles = painted(&mut c);
    assert_eq!(
        tiles
            .values()
            .filter(|v| **v == Color::rgb(183, 132, 255))
            .count(),
        300
    );
    assert_eq!(
        tiles
            .values()
            .filter(|v| **v == Color::rgb(255, 224, 85))
            .count(),
        100
    );
    assert!(c.drawn().len() <= 500);
    c.press(Key::Escape);
    assert!(c.plugin().mover.paints.is_empty());
    assert!(painted(&mut c).is_empty());
}

#[test]
fn include_and_exclude_can_refine_an_existing_area_without_losing_the_group() {
    let mut a = lamp(1, 3, 3, 0.);
    a.class.code = "wf_trg_enter".into();
    let mut b = lamp(2, 3, 4, 0.);
    b.class.code = "wf_act_move".into();
    let mut d = lamp(3, 3, 5, 0.);
    d.class.code = "chair_norja*4".into();
    let mut c = room(&[a.clone(), b.clone(), d.clone()]);
    start(&mut c);
    c.open(RoomPresets::MOVE_WINDOW).click("Area");
    c.click_tile((3, 3));
    c.click_tile((3, 5));
    assert_eq!(c.plugin().mover.selected.len(), 3);
    c.open(RoomPresets::MOVE_WINDOW)
        .click("Filter by class")
        .click("Edit names")
        .write("Include", "WF_*, chair_norja*3")
        .write("Exclude", "wf_trg_*");
    assert_eq!(c.plugin().mover.selected.len(), 1);
    assert!(c.plugin().mover.selected.contains_key(&b.id));
    assert_eq!(painted(&mut c).len(), 1);
    c.open(RoomPresets::MOVE_WINDOW)
        .write("Include", "chair_norja*4");
    assert!(c.plugin().mover.selected.contains_key(&d.id));
    let story = c.open(RoomPresets::MOVE_WINDOW).click("Show icons").story();
    assert!(
        story.contains("furni \"chair_norja*4\"") && story.contains("link \"wf_trg_*\""),
        "{story}"
    );
    c.open(RoomPresets::MOVE_WINDOW).click("chair_norja*4");
    assert_eq!(c.plugin().mover.selected.len(), 2);
    c.open(RoomPresets::MOVE_WINDOW).click("Clear filters");
    assert_eq!(c.plugin().mover.selected.len(), 3);
    assert_eq!(painted(&mut c).len(), 3);
}

#[test]
fn picking_classes_from_room_items_does_not_select_them() {
    let a = lamp(1, 3, 3, 0.);
    let mut b = lamp(2, 3, 3, 1.);
    b.class.code = "table".into();
    let mut c = room(&[a.clone(), b.clone()]);
    start(&mut c);
    c.open(RoomPresets::MOVE_WINDOW)
        .click("Filter by class")
        .click("Pick to include");
    pick(&mut c, &a);
    assert!(c.plugin().mover.selected.is_empty());
    c.open(RoomPresets::MOVE_WINDOW).click("Pick to exclude");
    pick(&mut c, &b);
    let story = c.open(RoomPresets::MOVE_WINDOW).story();
    assert!(
        story.contains("furni \"lamp\"") && story.contains("furni \"table\""),
        "{story}"
    );
    assert!(!story.contains("input \"Include\"") && !story.contains("input \"Exclude\""));
    pick(&mut c, &b);
    assert!(c.plugin().mover.selected.is_empty());
    c.open(RoomPresets::MOVE_WINDOW).click("Stack");
    c.click_tile((3, 3));
    assert_eq!(c.plugin().mover.selected.len(), 1);
    assert!(c.plugin().mover.selected.contains_key(&a.id));
    c.open(RoomPresets::MOVE_WINDOW).click("lamp");
    assert_eq!(c.plugin().mover.selected.len(), 1);
    c.open(RoomPresets::MOVE_WINDOW).click("table");
    assert_eq!(c.plugin().mover.selected.len(), 2);
}
