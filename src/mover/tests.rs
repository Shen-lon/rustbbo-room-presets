use super::*;
use crate::RoomPresets;
use plugins::testing::Client;

const TICK: Duration = Duration::from_millis(220);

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
    assert!(c.open(RoomPresets::MOVE_WINDOW).shows("Move furniture"));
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
fn movement_is_limited_to_the_ghost_budget_and_excludes_walls() {
    let mut items: Vec<_> = (1..=201).map(|id| lamp(id, 3, 4, 0.)).collect();
    let mut wall = lamp(202, 3, 4, 0.);
    wall.id.on_wall = true;
    items.push(wall);
    let mut c = room(&items);
    start(&mut c);
    c.open(RoomPresets::MOVE_WINDOW).click("Stack");
    c.click_tile((3, 4));
    assert!(c.plugin().mover.selected.is_empty());
    items.remove(200);
    c.when(|| Furniture.all(), items);
    c.click_tile((3, 4));
    assert_eq!(c.plugin().mover.selected.len(), 200);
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
    c.open(RoomPresets::TOOLBOX).click("Move furniture");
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
    assert!(!c.open(RoomPresets::PANEL).shows("Move furniture"));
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
