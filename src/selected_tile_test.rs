use super::*;
use plugins::testing::Client;
use serde_json::json;

#[test]
fn selected_tile_matches_size_and_returns_to_its_original_height_without_pickup() {
    let mut c = Client::with(RoomPresets::default());
    c.room_is_mine();
    c.when(|| Camera.zoom(), Zoom::Normal);
    c.when(|| Camera.is_mirrored(), false);
    c.when(|| Wired.can_edit(), true);
    c.when(
        || Me.about(),
        Some(Myself {
            id: 42,
            ..Default::default()
        }),
    );
    let lamp = OwnedFurni {
        id: -1,
        class: FurniClass {
            code: "lamp".into(),
            width: 1,
            length: 1,
            ..Default::default()
        },
        ..Default::default()
    };
    c.when(|| Inventory.furni(), vec![lamp.clone()]);
    let preset = json!({"furni":[{"id":1,"className":"lamp","rotation":0,
        "location":{"x":0,"y":0,"z":1.5}}]});
    c.when(|| Clipboard.read(), Some(preset.to_string()));
    crate::import_tests::mock_preview(&mut c, &preset, (5, 5), 0.0);
    let home = Tile::from((1, 1));
    let dest = Tile::from((5, 5));
    c.when(|| Room.height(dest), Some(0.0));
    let mut tile = Furni {
        id: 77.into(),
        tile: Some(home),
        owner_id: 42,
        height: 0.75,
        class: FurniClass {
            code: "tile_stackmagic2".into(),
            width: 2,
            length: 2,
            ..Default::default()
        },
        ..Default::default()
    };
    let id = tile.id;
    c.when(|| Furniture.with_id(id), Some(tile.clone()));
    c.open(RoomPresets::PANEL)
        .tab("Settings")
        .pick("Stacking", "Use a stack tile in the room")
        .pick("Stack tile size", "2 × 2")
        .tab("Copy");
    c.open(RoomPresets::PANEL)
        .tab("Paste")
        .click("From clipboard");
    c.wait(Duration::from_secs(3));
    assert!(c.click_tile(dest).is_cancelled());
    let tick = Duration::from_secs(1);
    c.wait(tick);
    assert!(c.open(RoomPresets::PANEL).shows("Select stack tile"));
    let mut wrong = tile.clone();
    wrong.id = 76.into();
    wrong.class.code = "tile_stackmagic".into();
    wrong.class.width = 1;
    wrong.class.length = 1;
    c.happens(Click::new(
        Target::Furni(wrong),
        Some(home),
        Held::default(),
    ));
    let story = c.open(RoomPresets::PANEL).story();
    assert!(story.contains("Choose a 2 × 2 stack tile"), "{story}");
    assert!(!story.contains("Paste here"));
    assert!(
        c.happens(Click::new(
            Target::Furni(tile.clone()),
            Some(home),
            Held::default()
        ))
        .is_cancelled()
    );
    c.open(RoomPresets::PANEL).click("Paste here");
    assert!(c.question().is_none());
    c.wait(tick);
    assert!(c.did(|| Furniture.move_to(id, dest, Direction::North)));
    assert!(!c.did(|| Inventory.place_at(lamp.id, dest)));

    tile.tile = Some(dest);
    c.when(|| Furniture.with_id(id), Some(tile.clone()));
    c.wait(tick);
    assert!(c.did(|| Outgoing::SetCustomStackingHeight.send((77i32, 150i32))));
    assert!(!c.did(|| Inventory.place_at(lamp.id, dest)));
    tile.height = 1.5;
    c.when(|| Furniture.with_id(id), Some(tile.clone()));
    c.wait(tick);
    assert!(c.did(|| Inventory.place_at(lamp.id, dest)));
    let placed = Furni {
        id: 91.into(),
        tile: Some(dest),
        owner_id: 42,
        height: 1.5,
        class: lamp.class.clone(),
        ..Default::default()
    };
    c.when(|| Furniture.with_id(placed.id), Some(placed.clone()));
    c.happens(FurniAdded { furni: placed });
    c.happens(FurniGone { furni: lamp });
    c.wait(tick);
    assert!(c.did(|| Furniture.move_to(id, home, Direction::North)));
    tile.tile = Some(home);
    c.when(|| Furniture.with_id(id), Some(tile.clone()));
    c.wait(tick);
    assert!(c.did(|| Outgoing::SetCustomStackingHeight.send((77i32, 75i32))));
    assert!(
        !c.open(RoomPresets::PANEL)
            .story()
            .contains("Paste complete")
    );
    tile.height = 0.75;
    c.when(|| Furniture.with_id(id), Some(tile));
    c.wait(tick);
    let story = c.open(RoomPresets::PANEL).story();
    assert!(story.contains("Paste complete"), "{story}");
    assert!(!c.did(|| Furniture.pick_up(id)));
}
