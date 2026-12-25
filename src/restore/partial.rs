//! Build a separate layout from confirmed shortages. Keep original IDs and
//! coordinates so selected furniture and empty spaces never shift.
use super::{Recipe, save};
use crate::preset::{Preset, Row};
use std::collections::{BTreeMap, BTreeSet};

impl Recipe {
    pub(crate) fn available(&self, source: &Preset, missing: &BTreeSet<i32>) -> (Preset, usize) {
        let mut p = source.clone();
        p.furni.retain(|f| !missing.contains(&f.id));
        let present = |v: &serde_json::Value| {
            v["furniId"]
                .as_i64()
                .is_some_and(|id| !missing.contains(&(id as i32)))
        };
        p.ads.retain(present);
        p.recolorables.retain(present);

        // A shortened selection could change what an effect or condition
        // does. Leave that box unconfigured instead of rewriting its targets.
        let broken = |row: &Row| {
            missing.contains(&row.wired_id)
                || row
                    .items
                    .iter()
                    .chain(&row.second_items)
                    .any(|id| missing.contains(id))
        };
        let depends_on = |row: &Row, absent: &BTreeSet<&str>| {
            let item = &source.furni[self.members[&row.wired_id]];
            item.class_name != "wf_var_reference"
                && row.variable_ids.iter().any(|id| {
                    self.names
                        .get(save::variable_parent(id))
                        .is_some_and(|name| absent.contains(name.as_str()))
                })
        };
        // Propagate missing local variable definitions, including aliases and
        // sub-variables. Never fall back to a same-named room variable.
        let mut absent = BTreeSet::new();
        let mut users = BTreeMap::<&str, Vec<&str>>::new();
        let mut pending = Vec::new();
        for row in &source.wired.variables {
            if broken(row) {
                pending.push(row.config.as_str());
            } else if source.furni[self.members[&row.wired_id]].class_name != "wf_var_reference" {
                for id in &row.variable_ids {
                    if let Some(name) = self.names.get(save::variable_parent(id)) {
                        users.entry(name).or_default().push(&row.config);
                    }
                }
            }
        }
        while let Some(name) = pending.pop() {
            if absent.insert(name)
                && let Some(dependents) = users.remove(name)
            {
                pending.extend(dependents);
            }
        }
        let w = &mut p.wired;
        w.variables_map
            .retain(|name, _| !absent.contains(name.as_str()));
        let mut skipped = 0;
        for rows in [
            &mut w.variables,
            &mut w.addons,
            &mut w.conditions,
            &mut w.selectors,
            &mut w.effects,
            &mut w.triggers,
        ] {
            rows.retain(|row| {
                if missing.contains(&row.wired_id) {
                    return false; // Already counted as a missing item.
                }
                if broken(row) || depends_on(row, &absent) {
                    skipped += 1;
                    return false;
                }
                // Recipe::new moved the validated bindings out of the source.
                if let Some(bindings) = self.bindings.get(&row.wired_id) {
                    p.bindings.extend_from_slice(bindings);
                }
                true
            });
        }
        (p, skipped)
    }
}
