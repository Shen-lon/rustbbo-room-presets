use super::*;
use crate::preset::Layout;
use crate::{decode::Definition, export::file_name};
use plugins::packets::Write;
use plugins::testing::Client;
use serde_json::{Value, json};

#[path = "outside_tests.rs"]
mod outside_tests;

fn item(id: i32, code: &str, x: i32) -> Furni {
    Furni {
        id: id.into(),
        class: FurniClass {
            code: code.into(),
            ..Default::default()
        },
        tile: Some((x, 8).into()),
        height: 2.5,
        direction: Direction::South,
        ..Default::default()
    }
}

fn table() -> Layout {
    Layout::new(
        vec![item(601, "wf_xtra_or_eval", 9), item(202, "lamp", 6)],
        &Details::default(),
    )
    .unwrap()
}

fn addon(id: i32) -> PacketIn {
    let mut body = Vec::new();
    (5, vec![202], 0, 300, id, "").write(&mut body);
    (vec![1, 0, 0], 0, 0, 0, 1, true).write(&mut body);
    (0, 0, 0, 0, false, 0, 0).write(&mut body);
    PacketIn::new(Incoming::WiredFurniAddon, body)
}

fn variables(last: bool) -> PacketIn {
    let mut body = Vec::new();
    (33, last, 0, 0).write(&mut body);
    PacketIn::new(Incoming::WiredAllVariablesDiffs, body)
}

#[test]
fn export_all_six_types_and_bindings() {
    let classes = [
        "wf_act_match_to_sshot",
        "wf_cnd_match_snapshot",
        "wf_trg_says_something",
        "wf_slc_furni_picks",
        "wf_xtra_or_eval",
        "wf_var_user",
    ];
    let mut furniture: Vec<_> = classes
        .iter()
        .enumerate()
        .map(|(i, c)| item(101 + i as i32, c, 8 + i as i32))
        .collect();
    furniture.push(item(904, "chair", 6));
    let mut wall = item(904, "poster", 8);
    wall.id.on_wall = true;
    wall.tile = None;
    furniture.push(wall);
    let mut layout = Layout::new(furniture, &Details::default()).unwrap();
    assert_eq!(layout.walls, 1);
    layout.set_base(2.0);
    layout.variables().insert("level".into(), "220".into());
    for id in 101..=106 {
        let config = match id {
            101 => "904,1,2,7,10,250;",
            103 => "hello  there ☼",
            106 => "level",
            _ => "",
        }
        .into();
        layout
            .add(Definition {
                id,
                config,
                items: if id == 105 { vec![102] } else { vec![904] },
                second_items: vec![904],
                variable_ids: vec!["-240".into(), "n".into()],
                options: vec![-10, 1],
                delay: 2,
                quantifier: 1,
                filter: true,
                inverse: false,
                ..Default::default()
            })
            .unwrap();
    }
    let bytes = layout.encode().unwrap();
    let json: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        json["furni"][0],
        json!({"className":"chair","id":1,"rotation":4,"name":"chair[0]","location":{"x":0,"y":0,"z":0.5}})
    );
    let w = &json["wired"];
    assert_eq!(w["effects"][0]["delay"], 2);
    assert_eq!(w["effects"][0]["config"], "");
    assert_eq!(w["effects"][0]["secondItems"], json!([1]));
    assert_eq!(w["effects"][0]["variableIds"], json!(["-240", "n"]));
    assert_eq!(w["conditions"][0]["quantifier"], 1);
    assert_eq!(w["triggers"][0]["config"], "hello  there ☼");
    assert_eq!(w["selectors"][0]["inverse"], false);
    assert_eq!(w["selectors"][0]["filter"], true);
    assert_eq!(w["addons"][0]["items"], json!([3]));
    assert_eq!(w["addons"][0]["furniSources"], json!([]));
    assert_eq!(w["variables"][0]["variableId"], "220");
    assert_eq!(
        json["bindings"],
        json!([{"furniId":1,"wiredId":2,"state":"1","rotation":2,"altitude":50,"location":{"x":1,"y":2}}])
    );
    // An opt-in path for the Java reader interoperability test. No files in regular tests.
    if let Some(path) = std::env::var_os("PRESETS_FIXTURE") {
        std::fs::write(path, bytes).unwrap();
    }
}

#[test]
fn captures_states_ads_and_recolorables() {
    let mut ads = item(50, "ads_background", 4);
    ads.state = 2;
    let color = item(55, "lamp_recolorable", 4);
    let mut details = Details::default();
    for (id, values) in [
        (
            50,
            vec![("imageUrl", "example.invalid/art"), ("offsetZ", "7")],
        ),
        (55, vec![("r", "255"), ("g", "0"), ("b", "5")]),
    ] {
        details.insert(
            id,
            crate::details::Detail {
                id,
                usage_policy: 1,
                values: values
                    .into_iter()
                    .map(|(k, v)| (k.to_owned(), v.to_owned()))
                    .collect(),
            },
        );
    }
    let mut l = Layout::new(vec![color, ads], &details).unwrap();
    l.set_base(2.0);
    let bytes = l.encode().unwrap();
    let v: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(v["furni"][1]["state"], "0");
    assert_eq!(v["adsBackgrounds"][0]["offsetZ"], "7");
    assert_eq!(v["recolorables"][0]["red"], "255");
    if let Some(path) = std::env::var_os("PRESETS_SPECIAL") {
        std::fs::write(path, bytes).unwrap();
    }
}

#[test]
fn names_are_safe_and_preserve_existing_files() {
    for raw in ["CON", "a:b*?", "☼", "../test.json", "NUL", "LPT3", "a name"] {
        assert!(plugins::files::is_name(&file_name(raw, 4, &[]).unwrap()))
    }
    assert_eq!(
        file_name("", 44, &["ROOM-44.json".into(), "room-44-2.json".into()]).unwrap(),
        "room-44-3.json"
    );
}

#[test]
fn waits_for_complete_variable_list_and_matching_editor() {
    let mut job = Export::new(1, table());
    let now = Duration::from_secs(3);
    assert!(job.layout.encode().is_err());
    assert_eq!(job.step(now, |_| Some(2.0)).unwrap(), Step::Wait);
    assert_eq!(job.step(now, |_| None).unwrap(), Step::Variables);
    for last in [false, true] {
        assert!(!job.receive(Incoming::WiredAllVariablesDiffs, &variables(last).body, now));
        assert_eq!(
            job.step(now, |_| None).unwrap(),
            if last { Step::Open(601) } else { Step::Wait }
        );
    }
    assert!(!job.receive(Incoming::WiredFurniAddon, &addon(600).body, now));
    assert!(!job.receive(Incoming::WiredFurniTrigger, &addon(601).body, now));
    assert!(!job.receive(Incoming::WiredFurniAddon, &[1, 2], now));
    assert!(job.receive(Incoming::WiredFurniAddon, &addon(601).body, now));
    assert!(!job.receive(Incoming::WiredFurniAddon, &addon(601).body, now));
    assert_eq!(job.step(now, |_| None).unwrap(), Step::Save);
}

#[test]
fn timeout_pauses_without_saving_and_can_retry_same_box() {
    let mut job = Export::new(1, table());
    let zero = Duration::ZERO;
    job.step(zero, |_| Some(0.0)).unwrap();
    job.step(zero, |_| None).unwrap();
    job.receive(
        Incoming::WiredAllVariablesDiffs,
        &variables(true).body,
        zero,
    );
    for t in [0, 4, 8] {
        assert_eq!(
            job.step(Duration::from_secs(t), |_| None).unwrap(),
            Step::Open(601)
        );
    }
    let fail = job.step(Duration::from_secs(12), |_| None).unwrap_err();
    assert!(fail.contains("601") && fail.contains("wf_xtra_or_eval"));
    job.paused = Some(fail);
    assert_eq!(
        job.step(Duration::from_secs(20), |_| None).unwrap(),
        Step::Wait
    );
    assert!(job.layout.encode().is_err());
    job.retry();
    assert_eq!(
        job.step(Duration::from_secs(21), |_| None).unwrap(),
        Step::Open(601)
    );
}

#[test]
fn export_can_skip_one_or_all_unreadable_wired_settings_and_keep_the_boxes() {
    for automatic in [false, true] {
        let mut c = builder(vec![
            item(601, "wf_xtra_or_eval", 6),
            item(602, "wf_xtra_or_eval", 7),
            item(202, "lamp", 8),
        ]);
        c.command(":exportall");
        c.wait(Duration::from_secs(1));
        c.happens(variables(true));
        c.wait(Duration::from_secs(14));
        assert!(c.plugin().latest.is_empty());
        let first = c.plugin().job.as_ref().unwrap().layout.next().unwrap().live;
        if automatic {
            c.open(RoomPresets::PANEL).toggle("Always skip errors");
        } else {
            c.open(RoomPresets::PANEL).click("Skip");
        }
        c.wait(Duration::from_secs(1));
        assert!(!c.happens(addon(first)).is_cancelled());
        let second = c.plugin().job.as_ref().unwrap().layout.next().unwrap().live;
        assert_ne!(first, second);
        if automatic {
            c.wait(Duration::from_secs(14));
        } else {
            assert!(c.happens(addon(second)).is_cancelled());
            c.wait(Duration::from_secs(1));
        }
        let result: serde_json::Value = serde_json::from_slice(&c.plugin().latest).unwrap();
        assert_eq!(result["furni"].as_array().unwrap().len(), 3);
        assert_eq!(
            result["wired"]["addons"].as_array().unwrap().len(),
            usize::from(!automatic)
        );
        assert!(c.plugin().status.contains(if automatic {
            "2 WIRED configurations skipped"
        } else {
            "1 WIRED configuration skipped"
        }));
        c.command(":exportall");
        c.wait(Duration::from_secs(1));
        assert!(!c.plugin().job.as_ref().unwrap().always_skip);
    }
}

#[test]
fn window_and_commands_work_in_sdk_and_leave_room_cancels() {
    let mut c = Client::with(RoomPresets::default());
    c.when(|| Wired.can_edit(), true);
    c.when(
        || Furniture.all(),
        vec![item(601, "wf_xtra_or_eval", 9), item(202, "lamp", 6)],
    );
    c.open(RoomPresets::PANEL)
        .write("Save name", "OR test")
        .click("Save whole room");
    c.wait(Duration::from_secs(1));
    assert!(c.did(|| Outgoing::WiredGetAllVariablesDiffs.send(0i32)));
    assert!(!c.happens(variables(true)).is_cancelled());
    c.wait(Duration::from_millis(400));
    assert!(c.did(|| Outgoing::Open.send(601)));
    assert!(!c.happens(addon(602)).is_cancelled());
    assert!(c.happens(addon(601)).is_cancelled());
    c.wait(Duration::from_secs(1));
    assert_eq!(c.plugin().last, "OR-test.json");
    let text = String::from_utf8(c.plugin().latest.clone()).unwrap();
    assert!(
        c.done()
            .iter()
            .any(|call| call.starts_with("Storage.write_bytes(\"OR-test.json\","))
    );
    c.open(RoomPresets::PANEL).click("Copy JSON");
    assert!(c.did(|| Clipboard.write(&text)));
    c.command(":exportroom");
    c.wait(Duration::from_secs(1));
    c.happens(RoomLeft { id: 1 });
    assert!(c.plugin().job.is_none());
    assert!(!c.happens(addon(601)).is_cancelled());
}

#[test]
fn export_all_command_ignores_an_unfinished_area_selection() {
    let mut c = builder(vec![item(1, "lamp", 1), item(2, "chair", 8)]);
    c.open(RoomPresets::PANEL).click("Select area");
    c.click_tile((1, 1));
    c.command(":exportall");
    c.wait(Duration::from_secs(2));
    let result: serde_json::Value = serde_json::from_slice(&c.plugin().latest).unwrap();
    assert_eq!(result["furni"].as_array().unwrap().len(), 2);
    assert!(c.plugin().picker.is_none());
}

#[test]
fn no_editor_rights_means_no_requests() {
    let mut c = Client::with(RoomPresets::default());
    c.when(|| Wired.can_edit(), false);
    c.command("exportroom");
    c.wait(Duration::from_secs(3));
    assert!(c.plugin().job.is_none() && c.plugin().snapshot.is_none());
    assert!(!c.did(|| Outgoing::WiredGetAllVariablesDiffs.send(0i32)));
}

#[test]
fn malformed_variable_chunk_invalidates_the_entire_response() {
    let mut job = Export::new(1, table());
    let now = Duration::from_secs(8);
    job.step(now, |_| Some(0.0)).unwrap();
    assert_eq!(job.step(now, |_| None).unwrap(), Step::Variables);
    let kind = Incoming::WiredAllVariablesDiffs;
    job.receive(kind, &variables(false).body, now);
    job.receive(kind, &[1, 2], now);
    job.receive(kind, &variables(true).body, now);
    assert_eq!(job.step(now, |_| None).unwrap(), Step::Wait);
    let later = now + Duration::from_secs(4);
    assert_eq!(job.step(later, |_| None).unwrap(), Step::Variables);
    job.receive(kind, &variables(true).body, later);
    assert_eq!(job.step(later, |_| None).unwrap(), Step::Open(601));
}

#[test]
fn furniture_only_saves_without_network_and_keeps_old_files() {
    let mut c = Client::with(RoomPresets::default());
    c.when(|| Wired.can_edit(), true);
    c.when(|| Furniture.all(), vec![item(1, "lamp", 1)]);
    for expected in ["Test.json", "Test-2.json"] {
        c.open(RoomPresets::PANEL)
            .write("Save name", "Test")
            .click("Save whole room");
        c.wait(Duration::from_secs(2));
        assert_eq!(c.plugin().last, expected);
        assert!(
            c.plugin()
                .status
                .starts_with(&format!("Saved {expected} (1 item)."))
        );
    }
    assert!(!c.did(|| Outgoing::WiredGetAllVariablesDiffs.send(0i32)));
    assert!(!c.did(|| Outgoing::Open.send(1)));
}

fn builder(items: Vec<Furni>) -> Client<RoomPresets> {
    let mut c = Client::with(RoomPresets::default());
    c.when(|| Wired.can_edit(), true);
    c.when(|| Furniture.all(), items);
    c
}

#[test]
fn area_without_a_name_replaces_last_copy_but_never_creates_a_file() {
    let mut c = builder(vec![item(1, "lamp", 1), item(2, "chair", 2)]);
    c.room_is_mine();
    c.has_furni("lamp");
    c.has_furni("tile_stackmagic");
    let panel = RoomPresets::PANEL;
    c.open(panel).click("Save whole room");
    c.wait(Duration::from_secs(2));
    assert_eq!(c.plugin().last, "room-1.json");
    let whole = c.plugin().latest.clone();
    assert_eq!(Storage.read_bytes("room-1.json").unwrap(), whole);
    c.forget();
    c.open(panel).write("Save name", "   ").click("Select area");
    c.click_tile((1, 8));
    c.open(panel).click("Use just this tile").click("Copy area");
    c.wait(Duration::from_secs(2));
    assert!(!c.done().iter().any(|s| s.contains("Storage.write_bytes")));
    assert!(c.plugin().last.is_empty());
    assert_eq!(Storage.names(), ["room-1.json"]);
    assert_eq!(Storage.read_bytes("room-1.json").unwrap(), whole);
    let text = String::from_utf8(c.plugin().latest.clone()).unwrap();
    let value: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value["furni"].as_array().unwrap().len(), 1);
    assert_eq!(value["furni"][0]["className"], "lamp");
    assert!(c.open(panel).shows("No file saved"));
    c.open(panel).click("Copy JSON");
    assert!(c.did(|| Clipboard.write(&text)));
    c.open(panel).tab("Paste").click("Last copy");
    c.wait(Duration::from_secs(3));
    assert!(c.open(panel).shows("1 tile, 1 item"));
    assert!(!c.done().iter().any(|s| s.contains("place_at")));
}

#[test]
fn named_areas_save_files_but_unnamed_command_copies_do_not() {
    let mut c = builder(vec![item(1, "lamp", 1)]);
    c.open(RoomPresets::PANEL).click("Select area");
    c.click_tile((1, 8));
    c.click_tile((3, 8));
    c.open(RoomPresets::PANEL)
        .write("Save name", "Lamp group")
        .click("Save");
    c.wait(Duration::from_secs(2));
    assert_eq!(c.plugin().last, "Lamp-group.json");
    assert_eq!(
        Storage.read_bytes("Lamp-group.json").as_ref(),
        Some(&c.plugin().latest)
    );
    c.forget();
    c.command(":copyarea 1 8 1 8");
    c.wait(Duration::from_secs(2));
    assert!(c.plugin().last.is_empty());
    assert!(!c.plugin().latest.is_empty());
    assert!(!c.done().iter().any(|s| s.contains("Storage.write_bytes")));
    assert_eq!(Storage.names(), ["Lamp-group.json"]);
}

#[test]
fn picker_includes_corners_and_stacks_and_only_captures_two_clicks() {
    let mut far = item(905, "lamp", 9);
    far.tile = Some((9, 9).into());
    let mut c = builder(vec![
        item(601, "wf_xtra_or_eval", 9),
        item(202, "lamp", 6),
        item(602, "wf_xtra_or_eval", 10),
        item(204, "chair", 9),
        far,
    ]);
    assert!(!c.click_tile((0, 0)).is_cancelled());
    c.open(RoomPresets::PANEL).click("Select area");
    assert!(
        !c.happens(Click::new(Target::Window, None, Held::default()))
            .is_cancelled()
    );
    assert!(c.click_tile((9, 8)).is_cancelled());
    assert!(c.click_tile((6, 7)).is_cancelled());
    assert!(!c.click_tile((3, 4)).is_cancelled());
    let picked = Area::between((6, 7).into(), (9, 8).into());
    assert_eq!(c.plugin().picker.unwrap().pick, Pick::Ready(picked));
    c.open(RoomPresets::PANEL).click("Copy area");
    c.wait(Duration::from_secs(1));
    assert!(c.plugin().picker.is_none());
    assert!(!c.happens(variables(true)).is_cancelled());
    c.wait(Duration::from_millis(400));
    assert!(c.did(|| Outgoing::Open.send(601)));
    assert!(!c.did(|| Outgoing::Open.send(602)));
    assert!(c.happens(addon(601)).is_cancelled());
    c.wait(Duration::from_secs(1));
    let v: Value = serde_json::from_slice(&c.plugin().latest).unwrap();
    assert_eq!(v["furni"].as_array().unwrap().len(), 3);
    assert_eq!(v["furni"][0]["location"], json!({"x":0,"y":1,"z":2.5}));
    assert_eq!(v["wired"]["addons"][0]["items"], json!([1]));
}

#[test]
fn single_tile_uses_furni_anchor_and_skips_adjacent_stack() {
    let lamp = item(5, "lamp", 8);
    let mut c = builder(vec![lamp.clone(), item(6, "chair", 8), item(7, "lamp", 9)]);
    c.open(RoomPresets::PANEL).click("Select area");
    assert!(
        c.happens(Click::new(
            Target::Furni(lamp),
            Some((9, 8).into()),
            Held::default()
        ))
        .is_cancelled()
    );
    c.open(RoomPresets::PANEL)
        .click("Use just this tile")
        .click("Copy area");
    c.wait(Duration::from_secs(2));
    let v: Value = serde_json::from_slice(&c.plugin().latest).unwrap();
    assert_eq!(v["furni"].as_array().unwrap().len(), 2);
    assert_eq!(v["furni"][1]["className"], "chair");
    assert!(!c.did(|| Outgoing::WiredGetAllVariablesDiffs.send(0i32)));
}

#[test]
fn area_command_preserves_blank_margin_and_ignores_outside_additions() {
    let mut c = builder(vec![item(10, "lamp", 6), item(12, "lamp", 9)]);
    c.command(":exportarea 8 9 4 3");
    c.happens(FurniAdded {
        furni: item(15, "chair", 10),
    });
    c.wait(Duration::from_secs(2));
    let v: Value = serde_json::from_slice(&c.plugin().latest).unwrap();
    assert_eq!(v["furni"].as_array().unwrap().len(), 1);
    assert_eq!(v["furni"][0]["location"], json!({"x":2,"y":5,"z":2.5}));
    c.command(":exportarea 4 3 8 9");
    c.happens(FurniRemoved {
        furni: item(10, "lamp", 6),
    });
    assert!(c.plugin().snapshot.is_none());
}

#[test]
fn invalid_or_empty_selection_cannot_start_a_full_room_export() {
    let mut c = builder(vec![item(10, "lamp", 6)]);
    for words in [
        "1 1 1",
        "3 2 bad 4",
        "-1 0 7 11",
        "1 2 3 4 5",
        "0 0 12 12",
        "1 1 1 1",
    ] {
        c.command(&format!(":exportarea {words}"));
        c.wait(Duration::from_secs(1));
        assert!(c.plugin().snapshot.is_none() && c.plugin().job.is_none());
        assert!(c.plugin().latest.is_empty());
        assert!(!c.plugin().status.is_empty());
    }
}

#[test]
fn escaping_reselecting_and_leaving_clear_the_picker() {
    let mut c = builder(vec![item(1, "lamp", 1)]);
    c.open(RoomPresets::PANEL).click("Select area");
    assert!(c.click_tile((2, 2)).is_cancelled());
    c.press(Key::Escape);
    assert!(!c.click_tile((3, 4)).is_cancelled());
    c.open(RoomPresets::PANEL).click("Select area");
    assert!(c.click_tile((2, 2)).is_cancelled());
    assert!(c.click_tile((4, 5)).is_cancelled());
    c.open(RoomPresets::PANEL).click("Select again");
    assert_eq!(c.plugin().picker.unwrap().pick, Pick::First);
    c.happens(RoomLeft { id: 1 });
    assert!(c.plugin().picker.is_none());
    assert!(!c.click_tile((3, 4)).is_cancelled());
}

#[test]
fn area_remaps_both_lists_and_snapshot_targets_from_the_same_origin() {
    let a = Area::parse("9 9 3 7").unwrap();
    let items = vec![
        item(901, "lamp", 2),
        item(202, "lamp", 6),
        item(500, "wf_act_match_to_sshot", 9),
    ];
    let mut index = Index::new(items, Some(a)).unwrap();
    assert!(index.process(&Details::default()).unwrap());
    let mut job = Export::new(1, index.layout);
    let mut scanned = vec![];
    job.step(Duration::ZERO, |t| {
        scanned.push(t);
        Some(if t == a.min { 1.0 } else { 2.0 })
    })
    .unwrap();
    assert_eq!(scanned.len(), 21);
    assert!(scanned.iter().all(|t| a.contains(*t)));
    job.layout
        .add(Definition {
            id: 500,
            items: vec![901, 202],
            second_items: vec![202, 901],
            config: "901,1,0,2,8,200;202,2,4,6,9,250;".into(),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(job.layout.omitted_links, 2);
    assert_eq!(job.layout.omitted_bindings, 1);
    let v: Value = serde_json::from_slice(&job.layout.encode().unwrap()).unwrap();
    let row = &v["wired"]["effects"][0];
    assert_eq!(row["items"], json!([1]));
    assert_eq!(row["secondItems"], json!([1]));
    assert_eq!(
        v["bindings"],
        json!([{"furniId":1,"wiredId":2,"state":"2","rotation":4,"altitude":150,"location":{"x":3,"y":2}}])
    );
    assert_eq!(v["furni"][0]["location"], json!({"x":3,"y":1,"z":1.5}));
}

#[test]
fn overlay_is_bounded_even_for_large_rooms() {
    for side in [0, 1, 19, 20, 99, 1023] {
        let mut overlay = Overlay::default();
        Area::between((0, 0).into(), (side, side).into()).draw(&mut overlay);
        let count = overlay.into_marks().len();
        assert!((1..=498).contains(&count));
    }
}
