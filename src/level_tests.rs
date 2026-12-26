use super::*;

const LEVEL: f32 = 2.0;

fn park_pair(second_z: f32) -> (Client<RoomPresets>, [Furni; 2]) {
    let mut c = room(
        json!({
            "furni":[
                {"id":13,"className":CLICK,"location":{"x":0,"y":0}},
                {"id":45,"className":TIMER,"location":{"x":1,"y":0}}
            ],
            "wired":{"triggers":[{"wiredId":13,"items":[45]}]}
        }),
        &[CLICK, TIMER],
    );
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
    c.when(|| Room.floor_height(PARK), Some(LEVEL));
    c.when(|| Room.height(PARK), Some(LEVEL));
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
    let make = |id: i32, code: &str, height| Furni {
        id: id.into(),
        tile: Some(PARK.into()),
        owner_id: 42,
        class: owned(-1, code).class,
        height,
        ..Default::default()
    };
    let pair = [make(8301, CLICK, LEVEL), make(7202, TIMER, second_z)];
    assert!(c.did(|| Inventory.place_at(-1, PARK)));
    stack(&mut c, &pair[..1]);
    // A high stack reading must never become the next trigger's base.
    c.when(|| Room.height(PARK), Some(80.0));
    c.when(|| Furniture.with_id(pair[0].id), Some(pair[0].clone()));
    c.happens(FurniAdded {
        furni: pair[0].clone(),
    });
    c.happens(FurniGone {
        furni: owned(-1, CLICK),
    });
    c.wait(TICK);
    assert!(c.did(|| Furniture.move_to(hid, PARK, Direction::North)));
    assert!(!c.did(|| Inventory.place_at(-2, PARK)));
    helper.tile = Some(PARK.into());
    c.when(|| Furniture.with_id(hid), Some(helper.clone()));
    c.when(
        || Furniture.near(PARK, 0),
        vec![pair[0].clone(), helper.clone()],
    );
    c.wait(TICK);
    assert!(c.did(|| Outgoing::SetCustomStackingHeight.send((501_i32, 200_i32))));
    assert!(!c.did(|| Inventory.place_at(-2, PARK)));
    helper.height = LEVEL;
    c.when(|| Furniture.with_id(hid), Some(helper.clone()));
    c.when(
        || Furniture.near(PARK, 0),
        vec![pair[0].clone(), helper.clone()],
    );
    c.when(|| Room.height(PARK), Some(LEVEL));
    c.wait(TICK);
    assert!(c.did(|| Inventory.place_at(-2, PARK)));
    c.when(|| Furniture.with_id(pair[1].id), Some(pair[1].clone()));
    c.happens(FurniAdded {
        furni: pair[1].clone(),
    });
    c.happens(FurniGone {
        furni: owned(-2, TIMER),
    });
    c.wait(TICK);
    assert!(c.did(|| Furniture.move_to(hid, home, Direction::North)));
    helper.tile = Some(home);
    stack(&mut c, &pair);
    c.when(|| Furniture.with_id(hid), Some(helper.clone()));
    c.wait(TICK);
    assert!(c.did(|| Outgoing::SetCustomStackingHeight.send((501_i32, 0_i32))));
    assert!(!c.done().iter().any(|s| s.contains("UpdateTrigger")));
    helper.height = 0.0;
    c.when(|| Furniture.with_id(hid), Some(helper));
    c.wait(TICK);
    (c, pair)
}

#[test]
fn shared_trigger_stack_uses_one_fixed_level_until_the_last_save() {
    let (mut c, mut pair) = park_pair(LEVEL);
    assert!(c.did(|| Outgoing::UpdateTrigger.send(((8301, 0, "", vec![7202]), (0, 0, 0, 0)))));
    assert_eq!(moves(&c), 2);
    success(&mut c);
    for (i, destination) in [ORIGIN, SECOND].into_iter().enumerate() {
        let f = &mut pair[i];
        assert!(c.did(|| Furniture.move_to(f.id, destination, Direction::North)));
        f.tile = Some(destination.into());
        f.height = 0.0;
        c.when(|| Furniture.with_id(f.id), Some(f.clone()));
        c.happens(FurniMoved {
            furni: f.clone(),
            from: Some(PARK.into()),
        });
        stack(&mut c, &pair[i + 1..]);
        c.wait(TICK);
    }
    let story = c.open(RoomPresets::PANEL).story();
    assert!(story.contains("Paste complete"), "{story}");
    assert_eq!(moves(&c), 4);
}

#[test]
fn consecutive_trigger_releases_use_the_same_tile_after_the_last_save() {
    let (mut c, mut pair) = park_pair(LEVEL);
    let id = FurniId::from(501);
    let home = (7, 2);
    let mut tile = Furniture.with_id(id).unwrap();
    for dest in [ORIGIN, SECOND] {
        c.when(|| Room.height(dest), Some(0.65));
    }
    c.forget();
    success(&mut c);
    for (i, dest) in [ORIGIN, SECOND].into_iter().enumerate() {
        let f = &mut pair[i];
        assert!(c.did(|| Furniture.move_to(id, dest, Direction::North)));
        assert!(!c.did(|| Furniture.move_to(id, home, Direction::North)));
        assert!(!c.did(|| Furniture.move_to(f.id, dest, Direction::North)));
        tile.tile = Some(dest.into());
        c.when(|| Furniture.with_id(id), Some(tile.clone()));
        c.wait(TICK);
        assert!(c.did(|| Furniture.move_to(f.id, dest, Direction::North)));
        f.tile = Some(dest.into());
        f.height = 0.;
        c.when(|| Furniture.with_id(f.id), Some(f.clone()));
        c.happens(FurniMoved {
            furni: f.clone(),
            from: Some(PARK.into()),
        });
        stack(&mut c, &pair[i + 1..]);
        c.wait(TICK);
    }
    assert!(c.did(|| Furniture.move_to(id, home, Direction::North)));
    assert_eq!(moves(&c), 5);
    tile.tile = Some(home.into());
    c.when(|| Furniture.with_id(id), Some(tile));
    c.wait(TICK);
    assert!(c.open(RoomPresets::PANEL).shows("Paste complete"));
}

#[test]
fn higher_trigger_pauses_before_saving_and_retry_does_not_drop_it_again() {
    let (mut c, mut pair) = park_pair(LEVEL + 0.65);
    let story = c.open(RoomPresets::PANEL).story();
    assert!(story.contains("Retry") && story.contains("7202"), "{story}");
    assert!(!c.done().iter().any(|s| s.contains("UpdateTrigger")));
    assert_eq!(moves(&c), 2);
    pair[1].height = LEVEL;
    stack(&mut c, &pair);
    c.when(|| Furniture.with_id(pair[1].id), Some(pair[1].clone()));
    c.happens(FurniMoved {
        furni: pair[1].clone(),
        from: Some(PARK.into()),
    });
    c.open(RoomPresets::PANEL).click("Retry");
    c.wait(TICK);
    assert!(c.did(|| Outgoing::UpdateTrigger.send(((8301, 0, "", vec![7202]), (0, 0, 0, 0)))));
    assert_eq!(
        c.done().iter().filter(|s| s.contains("place_at")).count(),
        2
    );
    assert_eq!(moves(&c), 2);
}
