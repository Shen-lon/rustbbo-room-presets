//! Trigger isolation through the real import panel and an in-memory SDK room.
use super::*;

type Point = (i32, i32);
const PARK: Point = (1, 1);
const PARK_NEXT: Point = (2, 1);

#[path = "level_tests.rs"]
mod level_tests;
const ORIGIN: Point = (3, 4);
const SECOND: Point = (4, 4);
const EFFECT: Point = (5, 4);
const CLICK: &str = "wf_trg_click_furni";
const TIMER: &str = "wf_trg_periodically";
const CALL: &str = "wf_act_call_stacks";
const TICK: Duration = Duration::from_secs(1);

#[test]
fn existing_trigger_on_effect_destination_blocks_confirmation_without_moving_it() {
    let mut c = room(
        json!({"furni":[{"id":7,"className":CALL,"location":{"x":0,"y":0}}],
            "wired":{"effects":[{"wiredId":7}]}}),
        &[CALL],
    );
    load(&mut c);
    c.when(|| Room.height(ORIGIN), Some(0.0));
    assert!(c.click_tile(ORIGIN).is_cancelled());
    c.wait(TICK);
    c.when(
        || Furniture.all(),
        vec![Furni {
            id: 9123.into(),
            tile: Some(ORIGIN.into()),
            class: owned(-5, TIMER).class,
            ..Default::default()
        }],
    );
    c.open(RoomPresets::PANEL).click("Paste here");
    assert!(c.question().is_none());
    c.wait(TICK);
    let panel = c.open(RoomPresets::PANEL).story();
    assert!(panel.contains("Existing trigger 9123"), "{panel}");
    assert_eq!(moves(&c), 0);
    assert!(!c.done().iter().any(|s| s.contains("place_at")));
}

#[test]
fn unsafe_snapshot_of_a_trigger_is_rejected_before_placing_anything() {
    let action = "wf_act_match_to_sshot";
    let mut c = room(
        json!({"furni":[{"id":9,"className":action,"location":{"x":0,"y":0}},
            {"id":42,"className":TIMER,"location":{"x":1,"y":0}}],
            "wired":{"effects":[{"wiredId":9,"items":[42]}]},
            "bindings":[{"wiredId":9,"furniId":42,"location":{"x":3,"y":1}}]}),
        &[action, TIMER],
    );
    load(&mut c);
    let panel = c.open(RoomPresets::PANEL).story();
    assert!(
        panel.contains("WIRED #9") && panel.contains("trigger #42"),
        "{panel}"
    );
    assert!(!panel.contains("Paste here"));
    assert!(!c.done().iter().any(|s| s.contains("place_at")));
}

#[test]
fn timeout_and_late_success_leave_every_trigger_parked() {
    let (mut c, _) = awaiting_last_save();
    c.wait(Duration::from_secs(10));
    let panel = c.open(RoomPresets::PANEL).story();
    assert!(
        panel.contains("Save timed out") && panel.contains("Retry"),
        "{panel}"
    );
    success(&mut c);
    assert_eq!(moves(&c), 0);
    c.open(RoomPresets::PANEL).click("Stop pasting");
    assert!(
        c.open(RoomPresets::PANEL)
            .story()
            .contains("2 parked at (1, 1)")
    );
}

fn supported_stack() -> Client<RoomPresets> {
    room(
        json!({
            "furni":[
                {"id":22,"className":CALL,"location":{"x":0,"y":0,"z":0.65}},
                {"id":13,"className":CLICK,"location":{"x":0,"y":0}}
            ],
            "wired":{
                "effects":[{"wiredId":22,"items":[13]}],
                "triggers":[{"wiredId":13,"items":[13]}]
            }
        }),
        &[CALL, CLICK],
    )
}

#[test]
fn needs_helper_before_importing_above_a_parked_trigger() {
    let mut c = supported_stack();
    choose_empty_area(&mut c);
    assert!(c.click_tile(PARK).is_cancelled());
    let panel = c.open(RoomPresets::PANEL).story();
    assert!(
        panel.contains("stack tile") && !panel.contains("Paste here"),
        "{panel}"
    );
    c.open(RoomPresets::PANEL)
        .click("Paste settings")
        .pick("Stacking", "Use a stack tile in the room")
        .click("Done");
    c.wait(Duration::from_secs(3));
    assert!(c.click_tile(ORIGIN).is_cancelled());
    c.wait(TICK);
    let panel = c.open(RoomPresets::PANEL).story();
    assert!(
        panel.contains("Click an empty spot for the triggers") && !panel.contains("Paste here"),
        "{panel}"
    );
    assert!(!c.done().iter().any(|s| s.contains("place_at")));
}

#[test]
fn insert_trigger_under_effect_only_after_saves_and_helper_confirmation() {
    let mut c = supported_stack();
    let home = Tile::from((7, 2));
    let mut helper = Furni {
        id: 501.into(),
        tile: Some(home),
        owner_id: 42,
        class: owned(-5, "tile_stackmagic").class,
        ..Default::default()
    };
    let hid = helper.id;
    c.when(|| Furniture.with_id(hid), Some(helper.clone()));
    c.open(RoomPresets::PANEL)
        .tab("Settings")
        .pick("Stacking", "Use a stack tile in the room")
        .tab("Copy");
    choose_empty_area(&mut c);
    assert!(c.click_tile(PARK).is_cancelled());
    assert!(c.open(RoomPresets::PANEL).shows("Select stack tile"));
    assert!(
        c.happens(Click::new(
            Target::Furni(helper.clone()),
            Some(home),
            Held::default()
        ))
        .is_cancelled()
    );
    c.open(RoomPresets::PANEL).click("Paste here");
    assert!(c.question().is_none());
    c.wait(TICK);
    assert!(c.did(|| Inventory.place_at(-2, PARK)));
    let mut trigger = Furni {
        id: 800.into(),
        tile: Some(PARK.into()),
        owner_id: 42,
        class: owned(-2, CLICK).class,
        ..Default::default()
    };
    stack(&mut c, &[trigger.clone()]);
    placed(&mut c, owned(-2, CLICK), 800, PARK);
    c.wait(TICK);
    assert!(c.did(|| Furniture.move_to(hid, ORIGIN, Direction::North)));
    // The top can change before the helper actually moves.
    c.when(|| Room.height(ORIGIN), Some(0.65));
    c.wait(Duration::from_millis(400));
    assert!(!c.did(|| Inventory.place_at(-1, ORIGIN)));
    helper.tile = Some(ORIGIN.into());
    c.when(|| Furniture.with_id(hid), Some(helper.clone()));
    c.wait(TICK);
    assert!(c.did(|| Outgoing::SetCustomStackingHeight.send((501_i32, 65_i32))));
    helper.height = 0.65;
    c.when(|| Furniture.with_id(hid), Some(helper.clone()));
    c.wait(TICK);
    assert!(c.did(|| Inventory.place_at(-1, ORIGIN)));
    let effect = Furni {
        id: 880.into(),
        tile: Some(ORIGIN.into()),
        owner_id: 42,
        class: owned(-1, CALL).class,
        height: 0.65,
        ..Default::default()
    };
    c.when(|| Furniture.with_id(effect.id), Some(effect.clone()));
    c.when(|| Furniture.near(ORIGIN, 0), vec![effect.clone()]);
    c.when(|| Room.height(ORIGIN), Some(1.30));
    c.happens(FurniAdded { furni: effect });
    c.happens(FurniGone {
        furni: owned(-1, CALL),
    });
    c.wait(TICK);
    assert!(c.did(|| Furniture.move_to(hid, home, Direction::North)));
    helper.tile = Some(home);
    c.when(|| Furniture.with_id(hid), Some(helper.clone()));
    c.wait(TICK);
    assert!(c.did(|| Outgoing::SetCustomStackingHeight.send((501_i32, 0_i32))));
    helper.height = 0.0;
    c.when(|| Furniture.with_id(hid), Some(helper.clone()));
    c.wait(TICK);
    assert!(c.done().iter().any(|s| s.contains("UpdateAction")));
    success(&mut c);
    assert!(c.done().iter().any(|s| s.contains("UpdateTrigger")));
    assert_eq!(moves(&c), 2);
    success(&mut c);
    assert_eq!(moves(&c), 3);
    c.when(|| Room.height(ORIGIN), Some(0.0));
    c.wait(Duration::from_millis(400));
    assert!(!c.did(|| Furniture.move_to(trigger.id, ORIGIN, Direction::North)));
    helper.tile = Some(ORIGIN.into());
    c.when(|| Furniture.with_id(hid), Some(helper.clone()));
    c.wait(TICK);
    assert!(c.did(|| Furniture.move_to(trigger.id, ORIGIN, Direction::North)));
    trigger.tile = Some(ORIGIN.into());
    c.when(|| Furniture.with_id(trigger.id), Some(trigger.clone()));
    stack(&mut c, &[]);
    c.happens(FurniMoved {
        furni: trigger,
        from: Some(PARK.into()),
    });
    c.wait(TICK);
    assert_eq!(moves(&c), 5);
    helper.tile = Some(home);
    c.when(|| Furniture.with_id(hid), Some(helper));
    c.wait(TICK);
    let panel = c.open(RoomPresets::PANEL).story();
    assert!(panel.contains("Paste complete"), "{panel}");
    assert_eq!(
        c.done().iter().filter(|s| s.contains("place_at")).count(),
        2
    );
}

fn choose_empty_area(c: &mut Client<RoomPresets>) {
    for code in [CLICK, TIMER] {
        c.when(
            || Furniture.shape(code),
            Some(FurniShape {
                height: 0.65,
                directions: vec![Direction::North, Direction::East],
            }),
        );
    }
    for tile in [ORIGIN, SECOND, EFFECT, PARK] {
        c.when(|| Room.floor_height(tile), Some(0.0));
        c.when(|| Room.height(tile), Some(0.0));
        c.when(|| Furniture.near(tile, 0), Vec::new());
    }
    load(c);
    assert!(c.click_tile(ORIGIN).is_cancelled());
    c.wait(TICK);
    let panel = c.open(RoomPresets::PANEL).story();
    assert!(
        panel.contains("Click an empty spot for the triggers"),
        "{panel}"
    );
    assert!(!panel.contains("Paste here"), "{panel}");
}

fn moves(c: &Client<RoomPresets>) -> usize {
    c.done()
        .iter()
        .filter(|s| s.contains("Furniture.move_to"))
        .count()
}

fn stack(c: &mut Client<RoomPresets>, parked: &[Furni]) {
    for at in [PARK, PARK_NEXT] {
        let local: Vec<_> = parked
            .iter()
            .filter(|f| f.tile == Some(at.into()))
            .cloned()
            .collect();
        let top = local.iter().map(|f| f.height + 0.65).fold(0.0, f32::max);
        c.when(|| Furniture.near(at, 0), local);
        c.when(|| Room.height(at), Some(top));
    }
}

fn success(c: &mut Client<RoomPresets>) {
    c.happens(PacketIn::new(Incoming::WiredSaveSuccess, vec![]));
    c.wait(TICK);
}

/// One configured, self-linked trigger and one unconfigured trigger, both
/// selected by the effect. The preset, inventory and room IDs all differ.
fn awaiting_last_save() -> (Client<RoomPresets>, Vec<Furni>) {
    let mut c = room(
        json!({
            "furni":[
                {"id":22,"className":CALL,"location":{"x":2,"y":0}},
                {"id":13,"className":CLICK,"location":{"x":0,"y":0}},
                {"id":45,"className":TIMER,"location":{"x":1,"y":0}}
            ],
            "wired":{
                "effects":[{"wiredId":22,"items":[13,45]}],
                "triggers":[{"wiredId":13,"items":[13]}]
            }
        }),
        &[CALL, CLICK, TIMER],
    );
    choose_empty_area(&mut c);
    assert!(c.click_tile(PARK).is_cancelled());
    c.open(RoomPresets::PANEL).click("Paste here");
    assert!(!c.done().iter().any(|s| s.contains("place_at")));
    assert!(c.question().is_none());
    let mut parked = Vec::new();
    for (inv, code, id, at) in [(-2, CLICK, 8301, PARK), (-3, TIMER, 7202, PARK_NEXT)] {
        c.wait(TICK);
        assert!(c.did(|| Inventory.place_at(inv, at)), "{:?}", c.done());
        let item = owned(inv, code);
        let f = Furni {
            id: id.into(),
            tile: Some(at.into()),
            owner_id: 42,
            class: item.class.clone(),
            height: 0.0,
            ..Default::default()
        };
        parked.push(f.clone());
        stack(&mut c, &parked);
        c.when(|| Furniture.with_id(f.id), Some(f.clone()));
        c.happens(FurniAdded { furni: f });
        c.happens(FurniGone { furni: item });
    }
    c.wait(TICK);
    assert!(c.did(|| Inventory.place_at(-1, EFFECT)));
    placed(&mut c, owned(-1, CALL), 9444, EFFECT);
    c.wait(TICK);
    assert!(
        c.did(|| Outgoing::UpdateAction.send(((9444, 0, "", vec![8301, 7202]), (0, 0, 0, 0, 0))))
    );
    assert!(!c.done().iter().any(|s| s.contains("UpdateTrigger")));
    assert_eq!(moves(&c), 0);
    success(&mut c);
    assert!(c.did(|| Outgoing::UpdateTrigger.send(((8301, 0, "", vec![8301]), (0, 0, 0, 0)))));
    assert_eq!(moves(&c), 0);
    (c, parked)
}

#[test]
fn parked_triggers_keep_their_ids_and_wait_for_the_last_save_and_each_move() {
    let (mut c, mut parked) = awaiting_last_save();
    success(&mut c);
    for n in 1..=2 {
        assert_eq!(moves(&c), n);
        assert!(
            !c.open(RoomPresets::PANEL)
                .story()
                .contains("Paste complete")
        );
        let destination = |f: &Furni| if f.id.number == 8301 { ORIGIN } else { SECOND };
        let next = parked
            .iter()
            .position(|f| c.did(|| Furniture.move_to(f.id, destination(f), Direction::North)))
            .expect("move a parked trigger to its own destination");
        let mut f = parked.remove(next);
        let from = f.tile;
        let dest = destination(&f);
        f.tile = Some(dest.into());
        f.height = 0.0;
        stack(&mut c, &parked);
        c.when(|| Furniture.with_id(f.id), Some(f.clone()));
        c.when(|| Furniture.near(dest, 0), vec![f.clone()]);
        c.when(|| Room.height(dest), Some(0.65));
        c.happens(FurniMoved { furni: f, from });
        c.wait(TICK);
    }
    let panel = c.open(RoomPresets::PANEL).story();
    assert!(panel.contains("Paste complete"), "{panel}");
    assert_eq!(moves(&c), 2);
    assert_eq!(
        c.done().iter().filter(|s| s.contains("place_at")).count(),
        3
    );
    assert!(!c.done().iter().any(|s| s.contains("pick_up")));
}

#[test]
fn rejected_or_cancelled_save_never_releases_the_parked_stack() {
    for reject in [false, true] {
        let (mut c, _) = awaiting_last_save();
        if reject {
            let mut error = PacketIn::new(Incoming::WiredValidationError, vec![]);
            error.write(("invalid_furni_source_count", 0_i32));
            c.happens(error);
            c.wait(TICK);
            let panel = c.open(RoomPresets::PANEL).story();
            assert!(panel.contains("invalid_furni_source_count"), "{panel}");
        }
        c.open(RoomPresets::PANEL).click("Stop pasting");
        // A late save acknowledgement cannot release a stopped import.
        success(&mut c);
        assert_eq!(moves(&c), 0);
        assert!(!c.done().iter().any(|s| s.contains("pick_up")));
        assert!(
            !c.open(RoomPresets::PANEL)
                .story()
                .contains("Paste complete")
        );
    }
}

#[test]
fn skipping_a_failed_save_finishes_with_triggers_still_parked() {
    for automatic in [false, true] {
        let (mut c, _) = awaiting_last_save();
        if automatic {
            c.open(RoomPresets::PANEL).toggle("Always skip errors");
        }
        let mut error = PacketIn::new(Incoming::WiredValidationError, vec![]);
        error.write(("invalid_furni_source_count", 0_i32));
        c.happens(error);
        c.wait(TICK);
        if !automatic {
            let panel = c.open(RoomPresets::PANEL).story();
            assert!(
                panel.contains("8301") && panel.contains("Skip") && panel.contains("Retry"),
                "{panel}"
            );
            c.open(RoomPresets::PANEL).click("Skip");
        }
        success(&mut c);
        let panel = c.open(RoomPresets::PANEL).story();
        assert!(
            panel.contains("1 skipped")
                && panel.contains("2 parked")
                && panel.contains("1 WIRED saved"),
            "{panel}"
        );
        assert_eq!(moves(&c), 0);
        assert_eq!(
            c.done()
                .iter()
                .filter(|s| s.contains("UpdateTrigger"))
                .count(),
            1
        );
    }
}

#[test]
fn foreign_item_on_trigger_tile_pauses_release_without_repeating_the_saves() {
    let (mut c, mut parked) = awaiting_last_save();
    c.open(RoomPresets::PANEL).toggle("Always skip errors");
    let extra = Furni {
        id: 5566.into(),
        tile: Some(PARK.into()),
        class: owned(-5, "lamp").class,
        height: 1.3,
        ..Default::default()
    };
    parked.push(extra.clone());
    stack(&mut c, &parked);
    c.happens(FurniAdded {
        furni: extra.clone(),
    });
    success(&mut c);
    assert_eq!(moves(&c), 0);
    let panel = c.open(RoomPresets::PANEL).story();
    assert!(panel.contains("Retry"), "{panel}");
    assert!(!panel.contains("button \"Skip\""), "{panel}");
    parked.pop();
    stack(&mut c, &parked);
    c.happens(FurniRemoved { furni: extra });
    c.open(RoomPresets::PANEL).click("Retry");
    c.wait(TICK);
    assert_eq!(moves(&c), 1);
    for update in ["UpdateAction", "UpdateTrigger"] {
        assert_eq!(c.done().iter().filter(|s| s.contains(update)).count(), 1);
    }
}

#[test]
fn unconfigured_trigger_needs_an_empty_tile_outside_the_layout_and_snapshot() {
    let snapshot = "wf_act_match_to_sshot";
    let mut c = room(
        json!({
            "furni":[
                {"id":1,"className":TIMER,"location":{"x":0,"y":0}},
                {"id":2,"className":"lamp","location":{"x":1,"y":0}},
                {"id":3,"className":snapshot,"location":{"x":2,"y":0}}
            ],
            "wired":{"effects":[{"wiredId":3,"items":[2]}]},
            "bindings":[{"wiredId":3,"furniId":2,"location":{"x":-1,"y":0},"rotation":2}]
        }),
        &[TIMER, "lamp", snapshot],
    );
    let mut lamp = owned(-2, "lamp");
    lamp.class.width = 2;
    c.when(
        || Inventory.furni(),
        vec![owned(-1, TIMER), lamp, owned(-3, snapshot)],
    );
    choose_empty_area(&mut c);
    let occupied = (2, 2);
    let lamp = Furni {
        id: 5566.into(),
        tile: Some(occupied.into()),
        class: owned(-5, "lamp").class,
        ..Default::default()
    };
    // A flat object can have the same height as the floor.
    c.when(|| Furniture.near(occupied, 0), vec![lamp]);
    c.when(|| Room.height(occupied), Some(0.0));
    // The host only reports anchor points through Furniture.near(tile, 0).
    let mut rug = owned(-6, "rug").class;
    rug.width = 2;
    c.when(
        || Furniture.all(),
        vec![Furni {
            id: 5567.into(),
            tile: Some((5, 2).into()),
            class: rug,
            ..Default::default()
        }],
    );
    for bad in [SECOND, (2, 4), (2, 5), occupied, (6, 2)] {
        assert!(c.click_tile(bad).is_cancelled());
        let panel = c.open(RoomPresets::PANEL).story();
        assert!(!panel.contains("Paste here"), "{bad:?} accepted. {panel}");
    }
    assert!(c.click_tile(PARK).is_cancelled());
    let panel = c.open(RoomPresets::PANEL).story();
    assert!(panel.contains("Paste here"), "{panel}");
    assert!(!c.done().iter().any(|s| s.contains("place_at")));
}

#[test]
fn spare_uses_another_part_of_the_room_when_the_trigger_neighbours_are_busy() {
    let mut c = room(
        json!({"furni":[{"id":1,"className":TIMER,"location":{"x":0,"y":0}}]}),
        &[TIMER, "tile_stackmagic"],
    );
    c.open(RoomPresets::PANEL)
        .tab("Settings")
        .pick("Stacking", "Drop a spare")
        .tab("Copy");
    choose_empty_area(&mut c);
    c.when(
        || Room.tiles(),
        vec![PARK.into(), ORIGIN.into(), (8, 9).into()],
    );
    for tile in [(0, 1), (2, 1), (1, 0), (1, 2)] {
        c.when(|| Room.height(tile), Some(1.));
    }
    assert!(c.click_tile(PARK).is_cancelled());
    let story = c.open(RoomPresets::PANEL).story();
    assert!(
        story.contains("Triggers at (1, 1)")
            && story.contains("Stack tile at (8, 9)")
            && story.contains("Paste here"),
        "{story}"
    );
    assert!(!story.contains("Select where to drop"));
    no_live_changes(&c);
}

#[test]
fn tight_trigger_spot_keeps_the_triggers_and_asks_for_a_separate_spare_spot() {
    let mut c = room(
        json!({"furni":[{"id":1,"className":TIMER,"location":{"x":0,"y":0}}]}),
        &[TIMER, "tile_stackmagic"],
    );
    c.open(RoomPresets::PANEL)
        .tab("Settings")
        .pick("Stacking", "Drop a spare")
        .tab("Copy");
    choose_empty_area(&mut c);
    c.when(|| Room.tiles(), vec![PARK.into(), ORIGIN.into()]);
    for tile in [(0, 1), (2, 1), (1, 0), (1, 2)] {
        c.when(|| Room.height(tile), Some(1.0));
    }
    assert!(c.click_tile(PARK).is_cancelled());
    let story = c.open(RoomPresets::PANEL).story();
    assert!(
        story.contains("Select where to drop the stack tile"),
        "{story}"
    );
    assert!(
        story.contains("Triggers at (1, 1)") && !story.contains("Paste here"),
        "{story}"
    );
    assert!(c.click_tile(PARK).is_cancelled());
    assert!(
        c.open(RoomPresets::PANEL)
            .story()
            .contains("That spot is blocked")
    );
    let separate = (7, 7);
    c.when(|| Room.floor_height(separate), Some(0.0));
    c.when(|| Room.height(separate), Some(0.0));
    c.when(|| Furniture.near(separate, 0), Vec::new());
    assert!(c.click_tile(separate).is_cancelled());
    let story = c.open(RoomPresets::PANEL).story();
    assert!(
        story.contains("Triggers at (1, 1)")
            && story.contains("Stack tile at (7, 7)")
            && story.contains("Paste here"),
        "{story}"
    );
    assert!(!c.done().iter().any(|s| s.contains("place_at")));
}

#[test]
fn spare_and_triggers_share_one_selection_and_recheck_footprints() {
    let mut c = room(
        json!({"furni":[{"id":1,"className":TIMER,"location":{"x":0,"y":0}}]}),
        &[TIMER, "tile_stackmagic2"],
    );
    c.open(RoomPresets::PANEL)
        .tab("Settings")
        .pick("Stacking", "Drop a spare")
        .pick("Stack tile size", "2 × 2")
        .tab("Copy");
    choose_empty_area(&mut c);
    assert!(c.click_tile((2, 2)).is_cancelled());
    let panel = c.open(RoomPresets::PANEL).story();
    assert!(
        panel.contains("Stack tile at (3, 2)") && panel.contains("Paste here"),
        "{panel}"
    );
    assert!(!panel.contains("Select stack tile"));
    assert!(!c.done().iter().any(|s| s.contains("place_at")));
    c.open(RoomPresets::PANEL).click("Paste here");
    // A flat rug now overhangs the automatically selected helper footprint.
    let mut rug = owned(-8, "rug").class;
    rug.width = 2;
    c.when(
        || Furniture.all(),
        vec![Furni {
            id: 9200.into(),
            class: rug,
            tile: Some((3, 3).into()),
            ..Default::default()
        }],
    );
    assert!(c.question().is_none());
    c.wait(TICK);
    assert!(!c.done().iter().any(|s| s.contains("place_at")));
    let panel = c.open(RoomPresets::PANEL).story();
    assert!(
        panel.contains("Select where to drop the stack tile"),
        "{panel}"
    );
    c.when(|| Furniture.all(), vec![]);
    // The trigger square stays selected while the user chooses the spare.
    assert!(c.click_tile((3, 2)).is_cancelled());
    c.open(RoomPresets::PANEL).click("Paste here");
    assert!(c.question().is_none());
    c.wait(TICK);
    assert!(c.did(|| Inventory.place_at(-2, (3, 2))));
    placed(&mut c, owned(-2, "tile_stackmagic2"), 88, (3, 2));
    c.wait(TICK);
    assert!(c.did(|| Inventory.place_at(-1, (2, 2))));
}
