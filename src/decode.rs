//! Read the body (no length or header) of a WIRED editor event from PacketIn.
//! Based on the layouts in rustbbo 354807ed, proto/messages/wired/{definition,context,menu}.
//! Owned data is limited to the fields needed in a G-Presets export.

use plugins::prelude::Incoming;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default)]
pub(crate) struct Definition {
    pub id: i32,
    pub config: String,
    pub options: Vec<i32>,
    pub items: Vec<i32>,
    pub second_items: Vec<i32>,
    pub variable_ids: Vec<String>,
    pub furni_sources: Vec<i32>,
    pub user_sources: Vec<i32>,
    pub delay: i32,
    pub quantifier: i32,
    pub filter: bool,
    pub inverse: bool,
    pub variable_id: String,
    pub variables: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct VariableDiff {
    pub hash: i32,
    pub is_last_chunk: bool,
    pub removed: Vec<String>,
    pub variables: BTreeMap<String, String>,
}

const MAX_BODY: usize = 256 * 1024;
const REFERENCE_VARIABLE: i32 = 4;

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn new(body: &'a [u8]) -> Result<Self, String> {
        if body.len() > MAX_BODY {
            return Err("WIRED body exceeds the protocol size limit".into());
        }
        Ok(Self(body))
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let Some((head, tail)) = self.0.split_at_checked(n) else {
            return Err(format!(
                "Truncated WIRED field: need {n} bytes, have {}",
                self.0.len()
            ));
        };
        self.0 = tail;
        Ok(head)
    }

    fn int(&mut self) -> Result<i32, String> {
        let bytes = self
            .take(4)?
            .try_into()
            .map_err(|_| "Invalid WIRED integer")?;
        Ok(i32::from_be_bytes(bytes))
    }

    fn flag(&mut self) -> Result<bool, String> {
        Ok(self.take(1)?[0] != 0)
    }

    fn text(&mut self) -> Result<&'a str, String> {
        let bytes = self
            .take(2)?
            .try_into()
            .map_err(|_| "Invalid WIRED string length")?;
        let len = usize::from(u16::from_be_bytes(bytes));
        std::str::from_utf8(self.take(len)?).map_err(|_| "Invalid UTF-8 in WIRED string".into())
    }

    // Bound even the smallest possible representation before allocating or iterating.
    fn count(&mut self, min_width: usize) -> Result<usize, String> {
        let n = usize::try_from(self.int()?).map_err(|_| "Negative WIRED list size")?;
        if n > self.0.len() / min_width {
            return Err(format!(
                "WIRED list of {n} entries cannot fit in the remaining body"
            ));
        }
        Ok(n)
    }

    fn ints(&mut self) -> Result<Vec<i32>, String> {
        (0..self.count(4)?).map(|_| self.int()).collect()
    }

    fn skip_ints(&mut self) -> Result<(), String> {
        let count = self.count(4)?;
        self.take(count * 4)?;
        Ok(())
    }

    fn skip_strings(&mut self) -> Result<(), String> {
        for _ in 0..self.count(2)? {
            self.text()?;
        }
        Ok(())
    }

    fn strings(&mut self) -> Result<Vec<String>, String> {
        (0..self.count(2)?)
            .map(|_| self.text().map(str::to_owned))
            .collect()
    }

    fn variable(&mut self) -> Result<Variable<'a>, String> {
        let id = self.text()?;
        let kind = self.int()?;
        let name = self.text()?;
        self.take(8 + 9)?; // availability, target, nine capability flags
        if self.flag()? {
            for _ in 0..self.count(6)? {
                self.int()?;
                self.text()?;
            }
            if self.flag()? {
                self.text()?; // text connector fallback
            }
        }
        Ok(Variable { id, kind, name })
    }

    fn finish(self) -> Result<(), String> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "Unexpected {} trailing bytes in WIRED body",
                self.0.len()
            ))
        }
    }
}

struct Variable<'a> {
    id: &'a str,
    kind: i32,
    name: &'a str,
}

impl Variable<'_> {
    fn record(&self, map: &mut BTreeMap<String, String>) {
        // G-Presets includes only USER_CREATED records in variables_map.
        if self.kind == 0 && !self.name.is_empty() && !matches!(self.id, "" | "0" | "n") {
            map.insert(self.name.to_owned(), self.id.to_owned());
        }
    }
}

fn context(r: &mut Reader<'_>, out: &mut Definition, reference: bool) -> Result<(), String> {
    for _ in 0..r.count(4)? {
        match r.int()? {
            0 => {
                r.int()?; // room variable hash only, the names arrive in a separate diff
            }
            tag @ 1..=3 => {
                r.variable()?.record(&mut out.variables);
                if tag == 3 {
                    r.int()?; // global value
                } else {
                    let holders = r.count(8)?;
                    r.take(holders * 8)?;
                }
            }
            4 => {
                // Shared variables are candidates from other rooms. Never let
                // their IDs overwrite the current room's name -> alias map.
                for _ in 0..r.count(32)? {
                    r.int()?;
                    r.text()?;
                    let v = r.variable()?;
                    if reference
                        && v.name == out.config
                        && out.variable_ids.first().is_some_and(|id| id == v.id)
                    {
                        out.variable_id = v.id.to_owned();
                    }
                }
            }
            5 => {
                for _ in 0..r.count(26)? {
                    r.variable()?.record(&mut out.variables);
                }
            }
            6 => {
                for _ in 0..r.count(8)? {
                    r.int()?;
                    r.text()?;
                    r.text()?;
                }
            }
            7 => {
                r.skip_strings()?;
                r.skip_strings()?;
            }
            8 => {
                r.take(16)?; // leaderboard overlay, tile, candidate count
                for _ in 0..r.count(10)? {
                    r.text()?;
                    r.text()?;
                    r.take(6)?;
                }
            }
            tag @ (9 | 11) => {
                for _ in 0..r.count(6)? {
                    r.int()?;
                    r.text()?;
                    if tag == 11 {
                        r.flag()?; // context menu targets users
                    }
                }
            }
            10 => r.skip_strings()?,
            12 => {
                r.flag()?;
            }
            13 => r.skip_ints()?,
            tag => return Err(format!("Unknown WIRED context tag {tag}")),
        }
    }
    Ok(())
}

pub(crate) fn definition(name: Incoming, bytes: &[u8]) -> Result<Definition, String> {
    let mut r = Reader::new(bytes)?;
    r.int()?; // furniture selection limit
    let items = r.ints()?;
    let second_items = r.ints()?;
    r.int()?; // furniture type
    let mut out = Definition {
        id: r.int()?,
        config: r.text()?.to_owned(),
        options: r.ints()?,
        items,
        second_items,
        variable_ids: r.strings()?,
        furni_sources: r.ints()?,
        user_sources: r.ints()?,
        ..Definition::default()
    };
    let code = r.int()?;
    match name {
        Incoming::WiredFurniAction => out.delay = r.int()?,
        Incoming::WiredFurniCondition => out.quantifier = r.int()?,
        Incoming::WiredFurniSelector => {
            out.filter = r.flag()?;
            out.inverse = r.flag()?;
        }
        Incoming::WiredFurniTrigger | Incoming::WiredFurniAddon | Incoming::WiredFurniVariable => {}
        _ => return Err(format!("{name:?} is not a WIRED editor definition")),
    }
    r.flag()?; // advanced mode
    // Allowed choices and defaults are metadata. Keep the actual selections
    // above, including the hidden source slots and their original lengths.
    for _ in 0..2 {
        for _ in 0..r.count(4)? {
            r.skip_ints()?;
        }
    }
    r.skip_ints()?;
    r.skip_ints()?;
    r.flag()?; // allows wall items
    if name == Incoming::WiredFurniCondition {
        r.take(2)?; // quantifier type and condition inversion
    }
    let variable = name == Incoming::WiredFurniVariable;
    let reference = variable && code == REFERENCE_VARIABLE;
    context(&mut r, &mut out, reference)?;
    r.skip_ints()?; // default options
    r.finish()?;
    if variable && !reference {
        out.variable_id = out.variables.get(&out.config).cloned().unwrap_or_default();
    }
    Ok(out)
}

/// One WiredAllVariablesDiffs chunk. The hash identifies the resulting catalog.
/// Apply removals by ID and merge additions until is_last_chunk is true.
pub(crate) fn variable_map(bytes: &[u8]) -> Result<VariableDiff, String> {
    let mut r = Reader::new(bytes)?;
    let mut diff = VariableDiff {
        hash: r.int()?,
        is_last_chunk: r.flag()?,
        removed: r.strings()?,
        variables: BTreeMap::new(),
    };
    for _ in 0..r.count(30)? {
        r.int()?; // per-variable hash
        r.variable()?.record(&mut diff.variables);
    }
    r.finish()?;
    Ok(diff)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Incoming::{
        WiredAllVariablesDiffs, WiredFurniAction, WiredFurniAddon, WiredFurniCondition,
        WiredFurniSelector, WiredFurniTrigger, WiredFurniVariable,
    };

    // Independent wire fixtures. The counts in each integer slice are explicit.
    #[derive(Default)]
    struct Body(Vec<u8>);

    impl Body {
        fn ints(&mut self, values: &[i32]) -> &mut Self {
            for value in values {
                self.0.extend_from_slice(&value.to_be_bytes());
            }
            self
        }

        fn text(&mut self, value: &str) -> &mut Self {
            self.0
                .extend_from_slice(&(value.len() as u16).to_be_bytes());
            self.0.extend_from_slice(value.as_bytes());
            self
        }

        fn bytes(&mut self, bytes: &[u8]) -> &mut Self {
            self.0.extend_from_slice(bytes);
            self
        }

        fn variable(&mut self, id: &str, kind: i32, name: &str, connector: bool) -> &mut Self {
            self.text(id).ints(&[kind]).text(name).ints(&[10, 1]);
            self.bytes(&[0, 1, 1, 1, 0, 0, 0, 1, 1, u8::from(connector)]);
            if connector {
                self.ints(&[1, 3])
                    .text("three")
                    .bytes(&[1])
                    .text("fallback");
            }
            self
        }
    }

    fn fixture(name: Incoming, code: i32, config: &str, ctx: &Body) -> Vec<u8> {
        let mut b = Body::default();
        b.ints(&[5, 2, 11, 12, 1, 13, 300, 77]).text(config);
        b.ints(&[3, 10, -20, 1, 2]).text("99").text("n");
        b.ints(&[2, 100, 200, 1, 201, code]);
        match name {
            WiredFurniAction => {
                b.ints(&[-100]);
            }
            WiredFurniCondition => {
                b.ints(&[3]);
            }
            WiredFurniSelector => {
                b.bytes(&[1, 0]);
            }
            _ => {}
        }
        b.bytes(&[1]); // advanced
        b.ints(&[2, 2, 100, 0, 1, 200, 1, 2, 200, 201]); // allowed
        b.ints(&[2, 0, 200, 1, 200]).bytes(&[0]); // defaults, wall items
        if name == WiredFurniCondition {
            b.bytes(&[2, 1]);
        }
        b.bytes(&ctx.0).ints(&[2, 20, 21]);
        b.0
    }

    fn all_contexts() -> Body {
        let mut c = Body::default();
        c.ints(&[14, 0, 1234]);
        c.ints(&[1])
            .variable("10", 0, "table", false)
            .ints(&[1, 777, 5]);
        c.ints(&[2]).variable("11", 0, "score", true).ints(&[0]);
        c.ints(&[3]).variable("12", 0, "round", false).ints(&[99]);
        c.ints(&[4, 2, 101])
            .text("A")
            .variable("99", 0, "score", false);
        c.ints(&[102]).text("B").variable("98", 0, "score", false);
        c.ints(&[5, 1]).variable("13", 0, "timer", false);
        c.ints(&[6, 1, 1]).text("room").text("name");
        c.ints(&[7, 1]).text("p").ints(&[1]).text("c");
        c.ints(&[8, 1, 2, 3, 4, 1])
            .text("11")
            .text("score")
            .bytes(&[1, 0])
            .ints(&[3]);
        c.ints(&[9, 1, 123]).text("group");
        c.ints(&[10, 1]).text("path");
        c.ints(&[11, 1, 2]).text("menu").bytes(&[0]);
        c.ints(&[12]).bytes(&[1]).ints(&[13, 2, 1, 3]);
        c
    }

    #[test]
    fn reads_all_six_editor_types_and_preserves_selected_sources() {
        for name in [
            WiredFurniAction,
            WiredFurniCondition,
            WiredFurniTrigger,
            WiredFurniSelector,
            WiredFurniVariable,
            WiredFurniAddon,
        ] {
            let bytes = fixture(name, 1, "score", &all_contexts());
            let d = definition(name, &bytes).unwrap();
            assert_eq!(d.id, 77);
            assert_eq!(d.config, "score");
            assert_eq!(d.items, [11, 12]);
            assert_eq!(d.second_items, [13]);
            assert_eq!(d.options, [10, -20, 1]);
            assert_eq!(d.variable_ids, ["99", "n"]);
            assert_eq!(d.furni_sources, [100, 200]);
            assert_eq!(d.user_sources, [201]);
            assert_eq!(d.delay, if name == WiredFurniAction { -100 } else { 0 });
            assert_eq!(
                d.quantifier,
                if name == WiredFurniCondition { 3 } else { 0 }
            );
            assert_eq!(d.filter, name == WiredFurniSelector);
            assert!(!d.inverse);
            assert_eq!(
                d.variable_id,
                if name == WiredFurniVariable { "11" } else { "" }
            );
            assert_eq!(d.variables.len(), 4);
            assert_eq!(d.variables["score"], "11");
        }
    }

    #[test]
    fn external_id_does_not_replace_local_alias_or_invent_ids_from_hashes() {
        let bytes = fixture(WiredFurniVariable, 4, "score", &all_contexts());
        let reference = definition(WiredFurniVariable, &bytes).unwrap();
        assert_eq!(reference.variable_id, "99");
        assert_eq!(reference.variables["score"], "11");
        let mut hash = Body::default();
        hash.ints(&[1, 0, 123]);
        let bytes = fixture(WiredFurniVariable, 3, "café ☼", &hash);
        let context = definition(WiredFurniVariable, &bytes).unwrap();
        assert_eq!(context.config, "café ☼");
        assert!(context.variable_id.is_empty() && context.variables.is_empty());
    }

    #[test]
    fn diffs_report_completion_and_removed_ids_but_only_map_user_created_variables() {
        let mut b = Body::default();
        b.ints(&[10]).bytes(&[0]).ints(&[1]).text("old").ints(&[4]);
        b.ints(&[200]).variable("8", 0, "points", true);
        b.ints(&[201]).variable("-240", 1, "@state", false);
        b.ints(&[202]).variable("9", 2, "alias", false);
        b.ints(&[203]).variable("x", 3, "~dynamic", false);
        let diff = variable_map(&b.0).unwrap();
        assert_eq!(diff.hash, 10);
        assert!(!diff.is_last_chunk);
        assert_eq!(diff.removed, ["old"]);
        assert_eq!(diff.variables.len(), 1);
        assert_eq!(diff.variables["points"], "8");
        let mut final_chunk = Body::default();
        final_chunk.ints(&[10]).bytes(&[1]).ints(&[0, 0]);
        assert!(variable_map(&final_chunk.0).unwrap().is_last_chunk);
        for n in 0..b.0.len() {
            assert!(variable_map(&b.0[..n]).is_err());
        }
    }

    #[test]
    fn rejects_partial_malformed_or_unexpected_bodies() {
        let mut b = fixture(WiredFurniCondition, 0, "a", &all_contexts());
        for n in 0..b.len() {
            assert!(
                definition(WiredFurniCondition, &b[..n]).is_err(),
                "prefix {n}"
            );
        }
        assert!(definition(WiredAllVariablesDiffs, &b).is_err());
        b.push(0);
        assert!(definition(WiredFurniCondition, &b).is_err());
        let mut bad = Body::default();
        bad.ints(&[1, 9999]);
        assert!(definition(WiredFurniAddon, &fixture(WiredFurniAddon, 1, "", &bad)).is_err());
        for count in [-1, i32::MAX] {
            let mut bad = Body::default();
            bad.ints(&[0, count]);
            assert!(definition(WiredFurniTrigger, &bad.0).is_err());
        }
        assert!(variable_map(&vec![0; MAX_BODY + 1]).is_err());
    }
}
