use serde_json::{Value, json};
use std::collections::BTreeMap;

/// G-Presets 1.2.13 stores snapshot targets separately from the WIRED config.
/// Only the target ID still refers to the source room at this point.
pub(crate) fn extract(
    class_name: &str,
    wired_id: i32,
    config: &str,
    ids: &BTreeMap<i32, i32>,
    origin: (i32, i32),
    base_z: f64,
) -> Result<(String, Vec<Value>, usize), String> {
    if config.is_empty()
        || !matches!(
            class_name,
            "wf_act_match_to_sshot"
                | "wf_cnd_match_snapshot"
                | "wf_cnd_not_match_snap"
                | "wf_trg_stuff_state"
        )
    {
        return Ok((config.to_owned(), Vec::new(), 0));
    }

    let mut bindings = Vec::new();
    let mut skipped = 0;
    for (i, row) in config
        .trim_end_matches(';')
        .split_terminator(';')
        .enumerate()
    {
        let invalid = |field: &str| {
            format!(
                "WIRED {wired_id} snapshot row {} has invalid {field}",
                i + 1
            )
        };
        let number = |value: &str, field: &str| value.parse::<i32>().map_err(|_| invalid(field));
        // The wire format is id,state,rotation,x,y[,altitude]. N means absent.
        let mut fields = row.trim_end_matches(',').split(',');
        let mut required = || fields.next().ok_or_else(|| invalid("field count"));
        let room_id = number(required()?, "furniture ID")?;
        // An excluded object's remaining fields cannot affect the preset.
        let Some(&target) = ids.get(&room_id) else {
            skipped += 1;
            continue;
        };
        let state = required()?;
        let rotation = required()?;
        let x = required()?;
        // The Java reader short-circuits the pair when x is absent.
        let y = match fields.next() {
            Some(y) => y,
            None if x == "N" => "N",
            None => return Err(invalid("field count")),
        };
        let altitude = fields.next().unwrap_or("N");

        let mut binding = json!({"furniId": target, "wiredId": wired_id});
        if state != "N" {
            binding["state"] = json!(state);
        }
        if rotation != "N" {
            binding["rotation"] = json!(number(rotation, "rotation")?);
        }
        if x != "N" && y != "N" {
            let relative = |value, offset, axis| {
                number(value, axis)?
                    .checked_sub(offset)
                    .ok_or_else(|| invalid(axis))
            };
            binding["location"] = json!({
                "x": relative(x, origin.0, "x")?,
                "y": relative(y, origin.1, "y")?,
            });
        }
        if altitude != "N" {
            // Snapshot heights are already in hundredths of a tile.
            let base = (base_z * 100.0).round();
            if !(i32::MIN as f64..=i32::MAX as f64).contains(&base) {
                return Err(invalid("room height"));
            }
            let height = number(altitude, "altitude")?
                .checked_sub(base as i32)
                .ok_or_else(|| invalid("relative altitude"))?;
            binding["altitude"] = json!(height);
        }
        bindings.push(binding);
    }
    Ok((String::new(), bindings, skipped))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exports_sia_snapshot_shape_with_relative_positions_and_string_states() {
        let ids = BTreeMap::from([(901, 2664), (902, 2632)]);
        let (config, rows, skipped) = extract(
            "wf_act_match_to_sshot",
            2125,
            "901,0,4,37,41,300;902,N,0,38,42,598;",
            &ids,
            (7, 11),
            3.0,
        )
        .unwrap();
        assert!(config.is_empty());
        assert_eq!(skipped, 0);
        assert_eq!(
            rows,
            vec![
                json!({"furniId":2664,"wiredId":2125,"state":"0","rotation":4,
                       "location":{"x":30,"y":30},"altitude":0}),
                json!({"furniId":2632,"wiredId":2125,"rotation":0,
                       "location":{"x":31,"y":31},"altitude":298}),
            ]
        );
    }

    #[test]
    fn omits_unselected_targets_and_absent_fields() {
        let ids = BTreeMap::from([(5, 1)]);
        for class in [
            "wf_cnd_match_snapshot",
            "wf_cnd_not_match_snap",
            "wf_trg_stuff_state",
        ] {
            let (config, rows, skipped) = extract(
                class,
                7,
                "6,0,2,4,8,234;5,01,N,N,N;5,N,N,5,N,N;5,N,N,1,2,98;5,N,2,N",
                &ids,
                (3, 5),
                1.25,
            )
            .unwrap();
            assert!(config.is_empty());
            assert_eq!(skipped, 1);
            assert_eq!(
                rows,
                vec![
                    json!({"furniId":1,"wiredId":7,"state":"01"}),
                    json!({"furniId":1,"wiredId":7}),
                    json!({"furniId":1,"wiredId":7,"location":{"x":-2,"y":-3},"altitude":-27}),
                    json!({"furniId":1,"wiredId":7,"rotation":2}),
                ]
            );
        }
    }

    #[test]
    fn leaves_ordinary_text_and_empty_snapshots_untouched() {
        for (class, text) in [
            ("wf_act_show_message", "hi;  1,2,3,4,5"),
            ("wf_trg_stuff_state", ""),
        ] {
            assert_eq!(
                extract(class, 2, text, &BTreeMap::new(), (0, 0), 0.0).unwrap(),
                (text.to_owned(), Vec::new(), 0)
            );
        }
    }

    #[test]
    fn malformed_selected_snapshot_fails_without_partial_output() {
        let ids = BTreeMap::from([(5, 1)]);
        for bad in [
            "5,N,N",
            "5,N,bad,0,0",
            "5,N,N,0,0,no",
            "5,N,N,-2147483648,0",
        ] {
            let text = format!("5,N,0,1,1;{bad}");
            let err = extract("wf_act_match_to_sshot", 42, &text, &ids, (1, 0), 0.0).unwrap_err();
            assert!(err.contains("WIRED 42 snapshot row 2"));
        }
    }
}
