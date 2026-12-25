//! Validate the entire preset before the first placement. Array indexes stay
//! local to this plan. Only the importer can translate a preset ID to a room ID.
use crate::preset::{Kind, Place, Preset};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default)]
pub(crate) struct Plan {
    pub early: Vec<usize>,
    pub later: Vec<usize>,
    pub first_saves: Vec<(Kind, usize)>,
    pub last_saves: Vec<(Kind, usize)>,
    pub triggers: Vec<usize>,
    pub needs_support: bool,
}

fn priority(code: &str) -> bool {
    // Text input/output and filters may *use* a variable. They are ordinary
    // consumers, unlike the modifiers and visualisations belonging to it.
    code.starts_with("wf_var_")
        || code.starts_with("wf_xtra_var_")
        || code.starts_with("wf_xtra_varfx_")
}

fn validate_place(f: &Place) -> Result<(), String> {
    let p = &f.location;
    if f.id <= 0 {
        return Err(format!("Invalid preset furniture ID {}.", f.id));
    }
    if f.class_name.is_empty()
        || f.class_name
            .chars()
            .any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(format!("Invalid furniture class on preset ID {}.", f.id));
    }
    if !(0..1024).contains(&p.x)
        || !(0..1024).contains(&p.y)
        || !p.z.is_finite()
        || p.z < 0.0
        || p.z * 100.0 >= i32::MAX as f32
    {
        return Err(format!("Invalid location on preset ID {}.", f.id));
    }
    if f.rotation > 7 {
        return Err(format!("Invalid rotation on preset ID {}.", f.id));
    }
    if f.state
        .as_deref()
        .is_some_and(|s| s.parse::<i32>().is_err())
    {
        return Err(format!("Invalid numeric state on preset ID {}.", f.id));
    }
    Ok(())
}

fn number(row: &Value, key: &str) -> Option<i32> {
    row.get(key)?.as_i64()?.try_into().ok()
}

fn validate_extras(
    p: &Preset,
    ids: &BTreeMap<i32, usize>,
    configured: &[Option<(Kind, usize)>],
) -> Result<(), String> {
    let lookup = |row: &Value, field: &str| {
        number(row, field)
            .and_then(|id| ids.get(&id).copied())
            .ok_or_else(|| format!("Missing or unknown {field} in extra furniture data."))
    };
    let mut pairs = BTreeSet::new();
    for (i, row) in p.bindings.iter().enumerate() {
        let w = lookup(row, "wiredId")?;
        let target = lookup(row, "furniId")?;
        let Some((kind, index)) = configured[w] else {
            return Err(format!(
                "Missing WIRED configuration for binding {}.",
                i + 1
            ));
        };
        if !matches!(
            p.furni[w].class_name.as_str(),
            "wf_act_match_to_sshot"
                | "wf_cnd_match_snapshot"
                | "wf_cnd_not_match_snap"
                | "wf_trg_stuff_state"
        ) {
            return Err(format!(
                "Binding {} requires a configured snapshot WIRED.",
                i + 1
            ));
        }
        if !pairs.insert((w, target)) {
            return Err(format!("Duplicate target for snapshot binding {}.", i + 1));
        }
        if !p.wired.rows(kind)[index]
            .items
            .contains(&p.furni[target].id)
        {
            return Err(format!(
                "Target of binding {} is not selected by its WIRED.",
                i + 1
            ));
        }
        // A saved target may be outside the exported rectangle, so signed
        // snapshot offsets are legal even though placement offsets start at 0.
        if row
            .get("location")
            .is_some_and(|loc| number(loc, "x").is_none() || number(loc, "y").is_none())
            || (row.get("rotation").is_some() && !matches!(number(row, "rotation"), Some(0..=7)))
            || (row.get("altitude").is_some() && number(row, "altitude").is_none())
            || row
                .get("state")
                .is_some_and(|state| state.as_str().and_then(|s| s.parse::<i32>().ok()).is_none())
        {
            return Err(format!("Invalid snapshot binding {}.", i + 1));
        }
    }
    for row in &p.ads {
        let item = &p.furni[lookup(row, "furniId")?];
        if item.class_name != "ads_background" {
            return Err(format!(
                "Unexpected ad background on preset ID {}.",
                item.id
            ));
        }
    }
    for row in &p.recolorables {
        let item = &p.furni[lookup(row, "furniId")?];
        if !item.class_name.contains("recolorable") {
            return Err(format!("Unexpected color data on preset ID {}.", item.id));
        }
    }
    Ok(())
}

pub(crate) fn build(preset: &Preset) -> Result<Plan, String> {
    let items = &preset.furni;
    if items.is_empty() {
        return Err("The preset contains no floor furniture.".into());
    }
    let mut ids = BTreeMap::new();
    let mut early = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        validate_place(item)?;
        if ids.insert(item.id, i).is_some() {
            return Err(format!("Duplicate preset furniture ID {}.", item.id));
        }
        early.push(priority(&item.class_name));
    }

    let mut plan = Plan::default();
    let mut configured = vec![None; items.len()];
    let mut old_ids = BTreeSet::new();
    for (name, id) in &preset.wired.variables_map {
        if name.trim().is_empty() || matches!(id.as_str(), "" | "n" | "0") || !old_ids.insert(id) {
            return Err(format!(
                "Invalid or ambiguous variable mapping for {name:?}."
            ));
        }
    }
    // Configure the definitions before any variable add-ons. Other add-ons
    // (especially OR groups) follow their conditions. Triggers go last.
    for kind in [
        Kind::Variable,
        Kind::Condition,
        Kind::Selector,
        Kind::Effect,
        Kind::Addon,
        Kind::Trigger,
    ] {
        for (index, row) in preset.wired.rows(kind).iter().enumerate() {
            row.validate_outside()?;
            let id = row.wired_id;
            let &placement = ids
                .get(&id)
                .ok_or_else(|| format!("No furniture for WIRED preset ID {id}."))?;
            let class = &items[placement].class_name;
            if Kind::from_code(class) != Some(kind) {
                return Err(format!("{class} is not a {kind:?} WIRED (preset ID {id})."));
            }
            if configured[placement].replace((kind, index)).is_some() {
                return Err(format!("Duplicate WIRED configuration for preset ID {id}."));
            }
            let first = priority(class);
            let snapshot = matches!(
                class.as_str(),
                "wf_act_match_to_sshot"
                    | "wf_cnd_match_snapshot"
                    | "wf_cnd_not_match_snap"
                    | "wf_trg_stuff_state"
            );
            for target in row.items.iter().chain(&row.second_items) {
                let &linked = ids.get(target).ok_or_else(|| {
                    format!("WIRED preset ID {id} references missing furniture {target}.")
                })?;
                // Snapshot WIRED captures the live pose at save time. Never
                // move a parked trigger onto a stack, or record its parking tile.
                if snapshot && items[linked].is_trigger() {
                    return Err(format!(
                        "WIRED #{id} needs a snapshot of trigger #{target}. It cannot be captured safely while triggers are parked. No items placed."
                    ));
                }
                // A reference needs a live object ID, but that object's own
                // configuration can wait. Do not pull its entire graph forward.
                if first {
                    early[linked] = true;
                }
            }
            if first {
                plan.first_saves.push((kind, index));
            } else {
                plan.last_saves.push((kind, index));
            }
        }
    }
    validate_extras(preset, &ids, &configured)?;

    // A definition can sit on ordinary furniture, or on an unrelated WIRED.
    // One descending sweep finds the full supporting stack on each anchor
    // tile, including the supports for any selected targets above.
    let mut order: Vec<_> = (0..items.len()).collect();
    order.sort_unstable_by(|&a, &b| {
        let (a, b) = (&items[a], &items[b]);
        let (x, y) = (&a.location, &b.location);
        (x.x, x.y)
            .cmp(&(y.x, y.y))
            .then_with(|| x.z.total_cmp(&y.z))
            // Count same-height stacks as needing support if a trigger
            // shares that layer. Keep the order independent of preset IDs.
            .then_with(|| b.is_trigger().cmp(&a.is_trigger()))
            .then_with(|| a.id.cmp(&b.id))
    });
    let mut stack = None;
    for &i in order.iter().rev() {
        let pos = &items[i].location;
        if early[i] {
            if !matches!(stack, Some((x,y,_)) if (x,y)==(pos.x,pos.y)) {
                stack = Some((pos.x, pos.y, pos.z));
            }
        } else if let Some((x, y, top)) = stack {
            early[i] = (pos.x, pos.y) == (x, y) && pos.z < top;
        }
    }
    let mut below = None;
    for index in order {
        let item = &items[index];
        let pos = &item.location;
        if item.is_trigger() {
            // These indices remain in bottom-to-top order even when a
            // variable references a trigger in the first placement pass.
            plan.triggers.push(index);
            below = Some((pos.x, pos.y));
        } else if below == Some((pos.x, pos.y)) {
            plan.needs_support = true;
        }
        if early[index] {
            plan.early.push(index);
        } else {
            plan.later.push(index);
        }
    }
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn example() -> Preset {
        serde_json::from_value(json!({
            "furni":[
                {"id":25,"className":"wf_xtra_var_time_util","location":{"x":2,"y":1,"z":2.4}},
                {"id":99,"className":"wf_trg_says_something","location":{"x":2,"y":1,"z":4}},
                {"id":21,"className":"wf_var_context","location":{"x":2,"y":1,"z":1.2}},
                {"id":8,"className":"wf_act_change_var_val","location":{"x":2,"y":1}},
                {"id":5,"className":"wf_xtra_text_output_variable","location":{"x":0,"y":0}},
                {"id":4,"className":"wf_var_user","location":{"x":1,"y":2}},
                {"id":60,"className":"wf_xtra_varfx_hp","location":{"x":4,"y":0}},
                {"id":70,"className":"lamp","location":{"x":5,"y":0,"z":2}},
                {"id":71,"className":"block","location":{"x":5,"y":0}}
            ],
            "wired":{
                "variables":[{"wiredId":21,"config":"timer"},{"wiredId":4,"config":"points"}],
                "addons":[{"wiredId":5},{"wiredId":25},{"wiredId":60,"secondItems":[70]}],
                "triggers":[{"wiredId":99}],
                "effects":[{"wiredId":8,"items":[5]}],
                "variables_map":{"points":"200","timer":"201"}
            }
        }))
        .unwrap()
    }

    #[test]
    fn stacks_and_targets_precede_configuration_without_promoting_other_saves() {
        let mut p = example();
        for _ in 0..2 {
            let plan = build(&p).unwrap();
            let ids =
                |indexes: &[usize]| indexes.iter().map(|&i| p.furni[i].id).collect::<Vec<_>>();
            assert_eq!(ids(&plan.early), [4, 8, 21, 25, 60, 71, 70]);
            assert_eq!(ids(&plan.later), [5, 99]);
            assert_eq!(
                plan.first_saves,
                [
                    (Kind::Variable, 0),
                    (Kind::Variable, 1),
                    (Kind::Addon, 1),
                    (Kind::Addon, 2)
                ]
            );
            assert_eq!(
                plan.last_saves,
                [(Kind::Effect, 0), (Kind::Addon, 0), (Kind::Trigger, 0)]
            );
            p.furni.reverse();
        }
    }

    #[test]
    fn early_and_unconfigured_triggers_release_in_saved_height_order() {
        let mut p = example();
        let mut lower = p.furni[1].clone();
        lower.id = 150;
        lower.location.z = 0.0;
        p.furni.push(lower);
        p.wired.addons[1].items.push(99);
        let plan = build(&p).unwrap();
        assert!(plan.needs_support);
        assert!(plan.triggers.iter().all(|i| plan.early.contains(i)));
        assert_eq!(
            plan.triggers
                .iter()
                .map(|&i| p.furni[i].id)
                .collect::<Vec<_>>(),
            [150, 99]
        );
        // A tie with a non-trigger still needs a helper, irrespective of IDs.
        p.furni.last_mut().unwrap().location.z = 2.4;
        assert!(build(&p).unwrap().needs_support);
        p.furni.last_mut().unwrap().location.z = 2.6;
        assert!(!build(&p).unwrap().needs_support);
    }

    #[test]
    fn unconfigured_wired_furniture_and_external_aliases_are_valid() {
        let mut p = example();
        p.furni[2].class_name = "wf_var_reference".into();
        p.wired.variables[0].variable_id = Some(String::new());
        p.wired.variables[0].variable_ids.push("6633".into());
        assert!(build(&p).is_ok());
        p.wired = Default::default();
        let plan = build(&p).unwrap();
        assert!(plan.first_saves.is_empty() && plan.last_saves.is_empty());
        assert_eq!(plan.early.len() + plan.later.len(), p.furni.len());
    }

    #[test]
    fn broken_references_and_duplicate_rows_fail_before_placement() {
        let mut p = example();
        p.wired.addons[2].second_items.push(552);
        assert!(build(&p).unwrap_err().contains("552"));
        let mut p = example();
        p.wired.effects[0].wired_id = 4;
        assert!(build(&p).is_err());
        let mut p = example();
        p.wired.addons.push(p.wired.addons[1].clone());
        assert!(build(&p).is_err());
        let mut p = example();
        p.furni.push(p.furni[1].clone());
        assert!(build(&p).is_err());
        let mut p = example();
        p.furni[3].class_name = "wf_act_match_to_sshot".into();
        p.bindings
            .push(json!({"wiredId":8,"furniId":70,"location":{"x":-1,"y":2}}));
        assert!(build(&p).is_err());
        p.wired.effects[0].items.push(70);
        assert!(build(&p).is_ok());
        p.bindings.push(p.bindings[0].clone());
        assert!(build(&p).is_err());
        p.bindings.pop();
        p.bindings[0]["state"] = json!("invalid");
        assert!(build(&p).is_err());
        p.bindings[0]["state"] = json!("0");
        p.bindings[0]["furniId"] = json!(9012);
        assert!(build(&p).is_err());
    }

    #[test]
    fn rejects_invalid_placements() {
        for z in [f32::NAN, f32::INFINITY, -0.5] {
            let mut p = example();
            p.furni[0].location.z = z;
            assert!(build(&p).is_err());
        }
        let mut p = example();
        p.furni[0].rotation = 8;
        assert!(build(&p).is_err());
        p.furni[0].rotation = 0;
        p.furni[0].location.x = -1;
        assert!(build(&p).is_err());
        assert!(build(&Preset::default()).is_err());
    }
}
