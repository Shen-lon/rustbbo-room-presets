use super::*;
use std::collections::BTreeSet;

const ANYWAY: &str = "Paste the preset anyway";
const SECOND: Duration = Duration::from_secs(1);

fn preview_available(c: &mut Client<RoomPresets>) {
    load(c);
    c.open(RoomPresets::PANEL).click(ANYWAY);
    c.wait(Duration::from_secs(2));
    no_live_changes(c);
    assert!(c.click_tile((3, 4)).is_cancelled());
    c.wait(SECOND);
    no_live_changes(c);
}

#[test]
fn partial_paste_keeps_offsets_duplicates_and_confirmation() {
    let save = json!({"furni":[
        {"id":34,"className":"chair","location":{"x":0,"y":0}},
        {"id":73,"className":"lamp","location":{"x":2,"y":0}},
        {"id":2,"className":"lamp","location":{"x":3,"y":0}}
    ]});
    let mut c = room(save, &["lamp"]);
    c.when(|| Room.height((5, 4)), Some(0.0));
    preview_available(&mut c);
    let story = c.open(RoomPresets::PANEL).story();
    assert!(
        story.contains("Skipping 2 missing items") && story.contains("3 × 1 tiles, 1 item"),
        "{story}"
    );
    // Ghost::show is a query in the SDK mock. Repaint the handles to
    // verify exactly which pieces made it into the preview.
    c.command(":ghoststyle 60 plain");
    assert_eq!(changes(&c), 1);
    let expected = Ghost::new("lamp", (5, 4))
        .direction(Direction::North)
        .state(0)
        .height(0.0);
    assert!(changed(&c, 1001, &expected, Paint::new().opacity(60)));
    c.open(RoomPresets::PANEL).click("Paste here");
    let prompt = c.question().unwrap();
    assert!(
        prompt.contains("Paste 1 item") && prompt.contains("Skipping 2 missing items"),
        "{prompt}"
    );
    no_live_changes(&c);
    c.say_yes();
    c.wait(SECOND);
    assert!(c.did(|| Inventory.place_at(-1, (5, 4))));
    placed(&mut c, owned(-1, "lamp"), 9011, (5, 4));
    c.wait(SECOND);
    let story = c.open(RoomPresets::PANEL).story();
    assert!(
        story.contains("1 placed") && story.contains("2 skipped"),
        "{story}"
    );
    assert_eq!(
        c.done().iter().filter(|v| v.contains("place_at")).count(),
        1
    );
}

#[test]
fn changing_sources_checks_the_full_save_again_after_a_partial_preview() {
    let mut c = room(
        json!({"furni":[
            {"id":1,"className":"lamp","location":{"x":0,"y":0}},
            {"id":2,"className":"chair","location":{"x":1,"y":0}}
        ]}),
        &["lamp"],
    );
    preview_available(&mut c);
    c.when(
        || Inventory.furni(),
        vec![owned(-1, "lamp"), owned(-2, "chair")],
    );
    c.open(RoomPresets::PANEL)
        .pick("Furniture source", "Prefer inventory");
    c.wait(Duration::from_secs(3));
    let story = c.open(RoomPresets::PANEL).story();
    assert!(
        story.contains("2 items") && !story.contains("Skipping"),
        "{story}"
    );
    no_live_changes(&c);
}

#[test]
fn missing_spare_is_not_counted_as_a_layout_item_or_a_persistent_setting() {
    let mut c = room(lamp(), &["lamp"]);
    c.open(RoomPresets::PANEL)
        .tab("Settings")
        .pick("Stacking", "Drop a spare")
        .tab("Copy");
    preview_available(&mut c);
    let story = c.open(RoomPresets::PANEL).story();
    assert!(
        story.contains("Using natural stacking")
            && story.contains("Paste here")
            && !story.contains("Skipping"),
        "{story}"
    );
    assert_eq!(c.plugin().stacking, "Drop a spare");
    c.open(RoomPresets::PANEL)
        .click("Paste settings")
        .click("Done");
    assert!(c.open(RoomPresets::PANEL).shows("Paste here"));
    c.when(
        || Inventory.furni(),
        vec![owned(-1, "lamp"), owned(-2, "tile_stackmagic")],
    );
    c.open(RoomPresets::PANEL)
        .pick("Furniture source", "Prefer inventory");
    c.wait(Duration::from_secs(3));
    let restored = c.open(RoomPresets::PANEL).story();
    assert!(
        restored.contains("includes stack tile") && !restored.contains("Using natural stacking"),
        "{restored}"
    );
    no_live_changes(&c);
}

#[test]
fn no_available_pieces_cannot_start_an_empty_paste_or_drop_a_helper() {
    let mut c = room(lamp(), &["tile_stackmagic"]);
    c.open(RoomPresets::PANEL)
        .tab("Settings")
        .pick("Stacking", "Drop a spare")
        .tab("Copy");
    load(&mut c);
    let story = c.open(RoomPresets::PANEL).story();
    assert!(
        story.contains("No items are available") && !story.contains("Paste here"),
        "{story}"
    );
    assert!(!c.click_tile((3, 4)).is_cancelled());
    no_live_changes(&c);
}

#[test]
fn broken_trigger_is_placed_but_never_configured_or_released() {
    let trigger = "wf_trg_click_furni";
    let mut c = room(
        json!({"furni":[
        {"id":3,"className":trigger,"location":{"x":0,"y":0}},
        {"id":2,"className":"chair","location":{"x":1,"y":0}}
    ],"wired":{"triggers":[{"wiredId":3,"items":[2]}]}}),
        &[trigger],
    );
    let park = (1, 1);
    c.when(|| Room.height(park), Some(0.0));
    c.when(|| Room.floor_height(park), Some(0.0));
    c.when(|| Furniture.near(park, 0), Vec::new());
    preview_available(&mut c);
    let story = c.open(RoomPresets::PANEL).story();
    assert!(
        story.contains("1 missing item and 1 WIRED setup")
            && story.contains("Triggers stay parked"),
        "{story}"
    );
    c.open(RoomPresets::PANEL).click("Choose trigger area");
    assert!(c.click_tile(park).is_cancelled());
    c.open(RoomPresets::PANEL).click("Paste here");
    assert!(c.question().unwrap().contains("Triggers stay parked"));
    c.say_yes();
    c.wait(SECOND);
    assert!(c.did(|| Inventory.place_at(-1, park)));
    placed(&mut c, owned(-1, trigger), 3890, park);
    c.wait(Duration::from_secs(2));
    let story = c.open(RoomPresets::PANEL).story();
    assert!(
        story.contains("1 parked") && story.contains("2 skipped"),
        "{story}"
    );
    assert!(
        !c.done()
            .iter()
            .any(|v| v.contains("UpdateTrigger") || v.contains("Furniture.move_to"))
    );
}

#[test]
fn partial_recipe_keeps_only_complete_settings_and_their_snapshots() {
    let mut source: preset::Preset = serde_json::from_value(json!({
        "furni":[
            {"id":1,"className":"lamp","location":{"x":0,"y":0}},
            {"id":2,"className":"lamp","location":{"x":1,"y":0}},
            {"id":3,"className":"wf_act_match_to_sshot","location":{"x":2,"y":0}},
            {"id":4,"className":"wf_act_match_to_sshot","location":{"x":3,"y":0}},
            {"id":5,"className":"wf_act_toggle_state","location":{"x":4,"y":0}},
            {"id":6,"className":"wf_var_user","location":{"x":5,"y":0}},
            {"id":7,"className":"wf_act_change_var_val","location":{"x":6,"y":0}},
            {"id":8,"className":"wf_xtra_or_eval","location":{"x":7,"y":0}}
        ],
        "wired":{"effects":[
           {"wiredId":3,"items":[1]},
           {"wiredId":4,"items":[1,2]},
           {"wiredId":5,"secondItems":[2]},
           {"wiredId":7,"variableIds":["s54-property"]}
        ],"variables":[{"wiredId":6,"config":"points","variableId":"54"}],
        "variables_map":{"points":"54"},"addons":[{"wiredId":8}]},
        "bindings":[{"wiredId":3,"furniId":1},{"wiredId":4,"furniId":2}]
    }))
    .unwrap();
    let plan = plan::build(&source).unwrap();
    let recipe = restore::Recipe::new(&mut source, plan).unwrap();
    let (mut partial, skipped) = recipe.available(&source, &BTreeSet::from([2, 6, 8]));
    assert_eq!(skipped, 3);
    assert_eq!(partial.furni.len(), 5);
    assert_eq!(partial.wired.effects.len(), 1);
    assert_eq!(partial.wired.effects[0].wired_id, 3);
    assert_eq!(partial.bindings.len(), 1);
    assert_eq!(partial.bindings[0]["wiredId"], 3);
    assert!(partial.wired.addons.is_empty() && partial.wired.variables_map.is_empty());
    let plan = plan::build(&partial).unwrap();
    let filtered = restore::Recipe::new(&mut partial, plan).unwrap();
    filtered.validate_writes(&partial).unwrap();
    assert_eq!(source.furni.len(), 8);
    assert_eq!(source.wired.effects.len(), 4);
}
