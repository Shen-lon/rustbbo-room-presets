//! Serialize the *outgoing* editor update. Its field order differs from the
//! incoming editor definition. See Rustbbo 354807ed, wired/definition.rs.
use crate::preset::{Kind, OutsideItem, Row};
use plugins::packets::Write;
use plugins::prelude::{Outgoing, Tile};
use serde_json::Value;
use std::collections::BTreeMap;

const BODY_LIMIT: usize = 16 << 10;

pub(crate) fn variable_parent(id: &str) -> &str {
    id.strip_prefix('s')
        .and_then(|v| v.split_once('-'))
        .map_or(id, |v| v.0)
}

pub(crate) fn remap_variable(
    id: &str,
    variables: &BTreeMap<String, String>,
) -> Result<String, String> {
    // Built-ins, dynamic properties and empty slots are valid as-is.
    if matches!(id, "n" | "0" | "") || id.starts_with(['-', '~']) {
        return Ok(id.to_owned());
    }
    let resolve = |old: &str| {
        variables
            .get(old)
            .filter(|v| !matches!(v.as_str(), "" | "0" | "n"))
            .ok_or_else(|| format!("Could not resolve variable {old} in this room."))
    };
    // A sub-variable contains a reference to the parent variable followed
    // by a property suffix. That suffix may contain tabs and more hyphens.
    if let Some((parent, field)) = id.strip_prefix('s').and_then(|s| s.split_once('-')) {
        return Ok(format!("s{}-{field}", resolve(parent)?));
    }
    Ok(resolve(id)?.clone())
}

fn live_id(ids: &BTreeMap<i32, i32>, preset: i32) -> Result<i32, String> {
    ids.get(&preset)
        .copied()
        .ok_or_else(|| format!("Furniture {preset} has no confirmed room ID."))
}

// Keep the command and data together. The caller waits for WiredSaveSuccess
// before sending the next update. Use Packets.send(name, &body) for raw bytes.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build(
    kind: Kind,
    class: &str,
    row: &Row,
    bindings: &[Value],
    live: &BTreeMap<i32, i32>,
    variables: &BTreeMap<String, String>,
    _origin: Tile,
    _base: f32,
) -> Result<(Outgoing, Vec<u8>), String> {
    if Kind::from_code(class) != Some(kind) {
        return Err(format!(
            "WIRED {} is not the expected type ({class}).",
            row.wired_id
        ));
    }
    // The hotel captures snapshots from the current poses of selected items
    // at save time. G-Presets stores these poses in bindings, not in config.
    // The importer stages them before sending the update and restores on ack.
    if !bindings.is_empty() {
        if !matches!(
            class,
            "wf_act_match_to_sshot"
                | "wf_cnd_match_snapshot"
                | "wf_cnd_not_match_snap"
                | "wf_trg_stuff_state"
        ) {
            return Err(format!("Unexpected snapshot bindings for {class}."));
        }
        for binding in bindings {
            let target = binding["furniId"]
                .as_i64()
                .and_then(|n| i32::try_from(n).ok())
                .ok_or("Missing snapshot target ID.")?;
            if binding["wiredId"].as_i64() != Some(i64::from(row.wired_id))
                || !row.items.contains(&target)
            {
                return Err(format!(
                    "Snapshot target {target} is not selected by WIRED {}.",
                    row.wired_id
                ));
            }
        }
    }
    let oversized = || {
        format!(
            "WIRED {} exceeds Rustbbo's 16 KiB update limit.",
            row.wired_id
        )
    };
    let sources: &[i32] = if class == "wf_xtra_or_eval" {
        &[]
    } else {
        &row.furni_sources
    };
    row.validate_outside()?;
    let (outside, second_outside): (&[OutsideItem], &[OutsideItem]) = row
        .outside
        .as_ref()
        .map_or((&[], &[]), |links| (&links.items, &links.second_items));
    let integers = row.items.len()
        + row.second_items.len()
        + outside.len()
        + second_outside.len()
        + row.options.len()
        + sources.len()
        + row.user_sources.len();
    if integers > BODY_LIMIT / 4
        || row.variable_ids.len() > BODY_LIMIT / 2
        || row.config.len() > BODY_LIMIT
    {
        return Err(oversized());
    }
    let mut body = Vec::new();
    let targets = |items: &[i32], links: &[OutsideItem], out: &mut Vec<u8>| -> Result<(), String> {
        let count = items.len() + links.len();
        (count as i32).write(out);
        let mut inside = items.iter();
        let mut external = links.iter().peekable();
        for index in 0..count {
            if let Some(link) = external.next_if(|item| item.index == index) {
                link.furni_id.write(out);
            } else {
                let id = inside
                    .next()
                    .ok_or("Invalid outside furniture selection.")?;
                live_id(live, *id)?.write(out);
            }
        }
        Ok(())
    };
    live_id(live, row.wired_id)?.write(&mut body);
    row.options.write(&mut body);
    row.config.write(&mut body);
    targets(&row.items, outside, &mut body)?;
    let message = match kind {
        Kind::Effect => {
            row.delay.unwrap_or(0).write(&mut body);
            Outgoing::UpdateAction
        }
        Kind::Condition => {
            row.quantifier.unwrap_or(0).write(&mut body);
            Outgoing::UpdateCondition
        }
        Kind::Selector => {
            row.filter.unwrap_or(false).write(&mut body);
            row.inverse.unwrap_or(false).write(&mut body);
            Outgoing::UpdateSelector
        }
        Kind::Trigger => Outgoing::UpdateTrigger,
        Kind::Addon => Outgoing::UpdateAddon,
        Kind::Variable => Outgoing::UpdateVariable,
    };
    // The older OR add-on used [100]. Current definitions have no source
    // slots but still select conditions through the first target list.
    (sources.len() as i32).write(&mut body);
    for source in sources {
        source.write(&mut body);
    }
    row.user_sources.write(&mut body);
    (row.variable_ids.len() as i32).write(&mut body);
    for raw in &row.variable_ids {
        // A reference declaration points to a shared variable from another
        // room. Its ID is distinct from the local alias in variables_map.
        let id = if class == "wf_var_reference" {
            raw.clone()
        } else {
            remap_variable(raw, variables)?
        };
        if id.len() + 2 + body.len() > BODY_LIMIT {
            return Err(oversized());
        }
        id.write(&mut body);
    }
    targets(&row.second_items, second_outside, &mut body)?;
    if body.len() > BODY_LIMIT {
        return Err(oversized());
    }
    Ok((message, body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row() -> Row {
        serde_json::from_value(json!({
            "wiredId":1,"options":[-10],"items":[3],"secondItems":[2],
            "config":"☼","variableIds":["41","n"],"furniSources":[100],"userSources":[200],
            "delay":7,"quantifier":3,"filter":true,"inverse":false
        }))
        .unwrap()
    }

    fn update(class: &str, row: &Row) -> Result<(Outgoing, Vec<u8>), String> {
        build(
            Kind::from_code(class).unwrap(),
            class,
            row,
            &[],
            &BTreeMap::from([(1, 101), (2, 102), (3, 103)]),
            &BTreeMap::from([("41".into(), "84".into())]),
            (4, 5).into(),
            2.0,
        )
    }

    #[test]
    fn outgoing_bytes_match_six_update_layouts() {
        // Manually specified big-endian body, independent of the SDK writer.
        for (code, message, extra) in [
            (
                "wf_act_show_message",
                Outgoing::UpdateAction,
                &[0, 0, 0, 7][..],
            ),
            (
                "wf_cnd_match_snapshot",
                Outgoing::UpdateCondition,
                &[0, 0, 0, 3],
            ),
            ("wf_slc_furni_picks", Outgoing::UpdateSelector, &[1, 0]),
            ("wf_trg_says_something", Outgoing::UpdateTrigger, &[]),
            ("wf_xtra_random", Outgoing::UpdateAddon, &[]),
            ("wf_var_user", Outgoing::UpdateVariable, &[]),
        ] {
            let (out, bytes) = update(code, &row()).unwrap();
            let mut expected = vec![
                0, 0, 0, 101, 0, 0, 0, 1, 255, 255, 255, 246, 0, 3, 226, 152, 188, 0, 0, 0, 1, 0,
                0, 0, 103,
            ];
            expected.extend_from_slice(extra);
            expected.extend([
                0, 0, 0, 1, 0, 0, 0, 100, 0, 0, 0, 1, 0, 0, 0, 200, 0, 0, 0, 2, 0, 2, b'8', b'4',
                0, 1, b'n', 0, 0, 0, 1, 0, 0, 0, 102,
            ]);
            assert_eq!(out, message);
            assert_eq!(bytes, expected, "{code}");
        }
    }

    #[test]
    fn clears_obsolete_or_source_but_keeps_live_condition() {
        let (_, body) = update("wf_xtra_or_eval", &row()).unwrap();
        assert_eq!(&body[17..29], &[0, 0, 0, 1, 0, 0, 0, 103, 0, 0, 0, 0]);
    }

    #[test]
    fn local_aliases_subvariables_and_shared_references_have_distinct_ids() {
        let map = BTreeMap::from([("41".into(), "84".into())]);
        for id in ["-240", "~130", "n", "0", ""] {
            assert_eq!(remap_variable(id, &map).unwrap(), id);
        }
        assert_eq!(
            remap_variable("s41-2147420002-23\t0", &map).unwrap(),
            "s84-2147420002-23\t0"
        );
        assert!(remap_variable("54", &map).is_err());
        assert!(remap_variable("s54-2147420002-23", &map).is_err());
        let (_, body) = update("wf_var_reference", &row()).unwrap();
        assert_eq!(&body[47..49], b"41");
    }

    #[test]
    fn never_use_original_room_ids_on_resolution_failure() {
        let mut r = row();
        r.items.push(9);
        assert!(update("wf_act_show_message", &r).is_err());
        r = row();
        r.second_items.push(8);
        assert!(update("wf_act_show_message", &r).is_err());
        r = row();
        r.variable_ids.push("123".into());
        assert!(update("wf_act_show_message", &r).is_err());
        r = row();
        r.config = "x".repeat(BODY_LIMIT);
        assert!(update("wf_act_show_message", &r).is_err());
    }
}
