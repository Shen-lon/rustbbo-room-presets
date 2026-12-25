use super::*;
use crate::preset::{Kind, Preset};
use crate::reader::Reader;
use std::collections::BTreeMap;

fn selection(area: Option<Area>, room: Option<i32>) -> Layout {
    // Both external IDs collide with the preset's local IDs. Keep the two
    // namespaces apart even when a wall piece also has the same number.
    let mut wall = item(1, "poster", 3);
    wall.id.on_wall = true;
    wall.tile = None;
    let pieces = vec![
        item(1, "lamp", 2),
        item(2, "chair", 10),
        item(202, "lamp", 6),
        item(500, "wf_act_match_to_sshot", 9),
        item(77, "unrelated", 11),
        wall,
    ];
    let mut index = Index::with_outside(pieces, area, room).unwrap();
    assert!(index.process(&Details::default()).unwrap());
    let mut layout = index.layout;
    layout.set_base(2.0);
    layout
        .add(Definition {
            id: 500,
            items: vec![9999, 1, 202, 2],
            second_items: vec![202, 1],
            config: "1,1,0,2,8,200;202,2,4,6,9,250;".into(),
            ..Default::default()
        })
        .unwrap();
    layout
}

fn area() -> Option<Area> {
    Some(Area::parse("3 7 9 9").unwrap())
}

#[test]
fn area_always_keeps_outside_links_and_export_all_still_remaps_everything() {
    let mut c = builder(vec![item(601, "wf_xtra_or_eval", 9), item(202, "lamp", 6)]);
    let complete = |c: &mut Client<RoomPresets>| {
        c.wait(Duration::from_secs(1));
        c.happens(variables(true));
        c.wait(Duration::from_millis(400));
        assert!(c.happens(addon(601)).is_cancelled());
        c.wait(Duration::from_secs(1));
        serde_json::from_slice::<Value>(&c.plugin().latest).unwrap()
    };
    assert!(c.plugin().library.keep_links);
    c.open(RoomPresets::PANEL).click("Select area");
    assert!(c.click_tile((9, 8)).is_cancelled());
    assert!(c.click_tile((9, 8)).is_cancelled());
    c.open(RoomPresets::PANEL).click("Copy area");
    let partial = complete(&mut c);
    assert_eq!(partial["furni"].as_array().unwrap().len(), 1);
    let addon = &partial["wired"]["addons"][0];
    assert_eq!(addon["items"], json!([]));
    assert_eq!(
        addon["outside"],
        json!({
            "roomId":1,
            "items":[{"index":0,"furniId":202,"className":"lamp"}]
        })
    );
    c.open(RoomPresets::PANEL).click("Save whole room");
    let full = complete(&mut c);
    assert_eq!(full["furni"].as_array().unwrap().len(), 2);
    let addon = &full["wired"]["addons"][0];
    assert_eq!(addon["items"], json!([1]));
    assert!(addon.get("outside").is_none());
}

#[test]
fn selected_outside_ids_round_trip_in_order_without_moves_or_id_collisions() {
    let layout = selection(area(), Some(1));
    assert_eq!(layout.floor_count(), 2);
    assert_eq!(layout.saved_links, 3);
    assert_eq!(layout.omitted_links, 1);
    assert_eq!(layout.omitted_bindings, 1);
    let bytes = layout.encode().unwrap();
    let json: Value = serde_json::from_slice(&bytes).unwrap();
    let row = &json["wired"]["effects"][0];
    assert_eq!(row["items"], json!([1]));
    assert_eq!(row["secondItems"], json!([1]));
    assert_eq!(
        row["outside"],
        json!({
            "roomId":1,
            "items":[{"index":0,"furniId":1,"className":"lamp"},{"index":2,"furniId":2,"className":"chair"}],
            "secondItems":[{"index":1,"furniId":1,"className":"lamp"}]
        })
    );
    assert_eq!(json["bindings"].as_array().unwrap().len(), 1);
    assert_eq!(json["bindings"][0]["furniId"], 1);
    assert_eq!(json["bindings"][0]["state"], "2");
    let mut reader = Reader::new(bytes).unwrap();
    while !reader.batch().unwrap() {}
    let p = reader.preset;
    assert_eq!(p.outside_count(), 3);
    assert!(p.references_outside(1));
    assert!(p.references_outside(2));
    assert!(!p.references_outside(77));
    let plan = plan::build(&p).unwrap();
    assert_eq!(plan.early.len() + plan.later.len(), 2);
    let (message, body) = save::build(
        Kind::Effect,
        "wf_act_match_to_sshot",
        &p.wired.effects[0],
        &p.bindings,
        &BTreeMap::from([(1, 8100), (2, 8200)]),
        &BTreeMap::new(),
        (4, 5).into(),
        0.0,
    )
    .unwrap();
    let mut expected = Vec::new();
    (8200, 0, "", vec![1, 8100, 2]).write(&mut expected);
    (0, 0, 0, 0, vec![8100, 1]).write(&mut expected);
    assert_eq!(message, Outgoing::UpdateAction);
    assert_eq!(body, expected);
}

#[test]
fn full_export_and_disabled_area_export_keep_the_original_format() {
    let full = selection(None, None).encode().unwrap();
    assert_eq!(selection(None, Some(1)).encode().unwrap(), full);
    let partial = selection(area(), None);
    assert_eq!(partial.saved_links, 0);
    assert_eq!(partial.omitted_links, 4);
    for data in [full, partial.encode().unwrap()] {
        let json: Value = serde_json::from_slice(&data).unwrap();
        assert!(json["wired"]["effects"][0].get("outside").is_none());
        let p: Preset = serde_json::from_slice(&data).unwrap();
        assert_eq!(p.outside_count(), 0);
        assert!(p.check_outside().is_ok());
        assert!(p.wired.effects[0].check_outside().is_ok());
    }
}

#[test]
fn outside_links_require_the_same_room_and_exact_floor_id_and_class() {
    let p: Preset = serde_json::from_slice(&selection(area(), Some(1)).encode().unwrap()).unwrap();
    let mut c = Client::with(RoomPresets::default());
    c.when(|| Furniture.with_id(1.into()), Some(item(1, "lamp", 9)));
    assert!(p.check_outside().unwrap_err().contains("room ID 2"));
    let row = &p.wired.effects[0];
    c.when(|| Furniture.with_id(2.into()), Some(item(2, "lamp", 10)));
    assert!(row.check_outside().is_err());
    let mut wall = item(2, "chair", 10);
    wall.id.on_wall = true;
    c.when(|| Furniture.with_id(2.into()), Some(wall));
    assert!(row.check_outside().is_err());
    c.when(|| Furniture.with_id(2.into()), Some(item(2, "chair", 7)));
    p.check_outside().unwrap();
    row.check_outside().unwrap();
    c.when(|| Furniture.with_id(1.into()), None);
    assert!(row.check_outside().unwrap_err().contains("room ID 1"));
    c.enter_room("Another room");
    assert!(p.check_outside().unwrap_err().contains("belong to room 1"));
}

#[test]
fn invalid_outside_selection_slots_stop_import_during_planning() {
    let json: Value =
        serde_json::from_slice(&selection(area(), Some(1)).encode().unwrap()).unwrap();
    for (field, invalid) in [
        ("index", json!(0)),
        ("index", json!(3)),
        ("furniId", json!(0)),
        ("className", json!("")),
    ] {
        let mut copy = json.clone();
        copy["wired"]["effects"][0]["outside"]["items"][1][field] = invalid;
        let p: Preset = serde_json::from_value(copy).unwrap();
        assert!(plan::build(&p).unwrap_err().contains("invalid outside"));
    }
}

#[test]
fn import_rechecks_outside_links_before_dropping_and_again_before_saving() {
    let code = "wf_act_toggle_state";
    let fixture = json!({
        "furni":[{"id":1,"className":code,"location":{"x":0,"y":0}}],
        "wired":{"effects":[{"wiredId":1,"outside":{"roomId":1,
            "items":[{"index":0,"furniId":1,"className":"lamp"}],
            "secondItems":[{"index":0,"furniId":2,"className":"chair"}]
        }}]}
    });
    for remove in ["before click", "after drop", "never", "ignore outside"] {
        let mut c = Client::with(RoomPresets::default());
        c.room_is_mine();
        c.when(|| Wired.can_edit(), true);
        c.when(|| Camera.zoom(), Zoom::Normal);
        c.when(|| Camera.is_mirrored(), false);
        c.open(RoomPresets::PANEL)
            .tab("Settings")
            .pick("Stacking", supply::NATURAL);
        c.when(|| Clipboard.read(), Some(fixture.to_string()));
        crate::import_tests::mock_preview(&mut c, &fixture, (3, 4), 0.0);
        c.when(|| Room.height((3, 4)), Some(0.0));
        c.when(|| Furniture.with_id(1.into()), Some(item(1, "lamp", 8)));
        c.when(|| Furniture.with_id(2.into()), Some(item(2, "chair", 9)));
        let owned = c.has_furni(code);
        c.open(RoomPresets::PANEL).tab("Paste");
        if remove == "ignore outside" {
            c.when(|| Furniture.with_id(1.into()), None);
            c.when(|| Furniture.with_id(2.into()), None);
            c.open(RoomPresets::PANEL).toggle("Keep outside links");
        }
        c.open(RoomPresets::PANEL).click("From clipboard");
        c.wait(Duration::from_secs(3));
        assert!(c.click_tile((3, 4)).is_cancelled());
        c.wait(Duration::from_secs(1));
        if remove == "before click" {
            c.when(|| Furniture.with_id(1.into()), None);
        }
        c.open(RoomPresets::PANEL).click("Paste here");
        assert!(c.question().is_none());
        c.wait(Duration::from_secs(1));
        if remove == "before click" {
            assert!(!c.did(|| Inventory.place_at(owned.id, (3, 4))));
            continue;
        }
        assert!(c.did(|| Inventory.place_at(owned.id, (3, 4))));
        if remove == "after drop" {
            c.when(|| Furniture.with_id(2.into()), None);
        }
        let f = Furni {
            id: 700.into(),
            tile: Some((3, 4).into()),
            owner_id: Me.about().unwrap().id,
            class: owned.class.clone(),
            ..Default::default()
        };
        c.when(|| Furniture.with_id(f.id), Some(f.clone()));
        c.happens(FurniAdded { furni: f });
        c.happens(FurniGone { furni: owned });
        c.wait(Duration::from_secs(1));
        if remove == "after drop" {
            assert!(!c.done().iter().any(|s| s.contains("UpdateAction")));
        } else if remove == "ignore outside" {
            assert!(c.did(|| Outgoing::UpdateAction.send(((700, 0, "", 0), (0, 0, 0, 0, 0)))));
        } else {
            assert!(c.did(|| {
                Outgoing::UpdateAction.send(((700, 0, "", vec![1]), (0, 0, 0, 0, vec![2])))
            }));
        }
        assert!(
            !c.done()
                .iter()
                .any(|s| s.contains("move_to") || s.contains("pick_up"))
        );
    }
}
