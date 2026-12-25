//! Projection from Rustbbo's live IDs to G-Presets 1.2.13's relative coordinates
//! and 1-based furniture IDs. No transport, filesystem or room mutations here.
use crate::{area::Area, bindings, decode::Definition, details::Detail};
use plugins::prelude::{Furni, Incoming, Tile};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(crate) type Details = BTreeMap<i32, Detail>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Effect,
    Condition,
    Trigger,
    Selector,
    Addon,
    Variable,
}

impl Kind {
    pub fn from_code(code: &str) -> Option<Self> {
        let code = code.strip_prefix("wf_")?;
        Some(match code.split_once('_')?.0 {
            "act" => Self::Effect,
            "cnd" => Self::Condition,
            "trg" => Self::Trigger,
            "slc" => Self::Selector,
            "xtra" => Self::Addon,
            "var" => Self::Variable,
            _ => return None,
        })
    }

    pub fn reply(self) -> Incoming {
        match self {
            Self::Effect => Incoming::WiredFurniAction,
            Self::Condition => Incoming::WiredFurniCondition,
            Self::Trigger => Incoming::WiredFurniTrigger,
            Self::Selector => Incoming::WiredFurniSelector,
            Self::Addon => Incoming::WiredFurniAddon,
            Self::Variable => Incoming::WiredFurniVariable,
        }
    }
}

#[derive(Default, Debug, Clone, Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct Preset {
    pub furni: Vec<Place>,
    pub wired: WiredRows,
    pub bindings: Vec<Value>,
    #[serde(rename = "adsBackgrounds", skip_serializing_if = "Vec::is_empty")]
    pub ads: Vec<Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recolorables: Vec<Value>,
}

#[derive(Debug, Clone, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Place {
    pub id: i32,
    pub class_name: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub rotation: u8,
    pub location: Location,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
}

impl Place {
    pub fn preview_state(&self) -> i32 {
        self.state
            .as_deref()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0)
    }

    pub fn is_trigger(&self) -> bool {
        Kind::from_code(&self.class_name) == Some(Kind::Trigger)
    }
}

#[derive(Debug, Clone, Serialize, serde::Deserialize)]
pub(crate) struct Location {
    pub x: i32,
    pub y: i32,
    #[serde(default)]
    pub z: f32,
}

#[derive(Default, Debug, Clone, Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct WiredRows {
    pub effects: Vec<Row>,
    pub conditions: Vec<Row>,
    pub triggers: Vec<Row>,
    pub selectors: Vec<Row>,
    pub addons: Vec<Row>,
    pub variables: Vec<Row>,
    pub variables_map: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Row {
    pub wired_id: i32,
    #[serde(default)]
    pub config: String,
    #[serde(default)]
    pub items: Vec<i32>,
    #[serde(default)]
    pub second_items: Vec<i32>,
    #[serde(default)]
    pub options: Vec<i32>,
    #[serde(default)]
    pub variable_ids: Vec<String>,
    #[serde(default)]
    pub furni_sources: Vec<i32>,
    #[serde(default)]
    pub user_sources: Vec<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delay: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quantifier: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inverse: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variable_id: Option<String>,
}
impl WiredRows {
    pub fn rows(&self, kind: Kind) -> &[Row] {
        match kind {
            Kind::Effect => &self.effects,
            Kind::Condition => &self.conditions,
            Kind::Trigger => &self.triggers,
            Kind::Selector => &self.selectors,
            Kind::Addon => &self.addons,
            Kind::Variable => &self.variables,
        }
    }
}

#[derive(Debug)]
pub(crate) struct BoxRef {
    pub live: i32,
    pub kind: Kind,
    pub class: String,
}

impl std::fmt::Display for BoxRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} (room ID {})", self.class, self.live)
    }
}

#[derive(Default)]
pub(crate) struct Layout {
    pub area: Option<Area>,
    pub boxes: Vec<BoxRef>,
    pub walls: usize,
    pub missing_details: usize,
    pub omitted_links: usize,
    pub omitted_bindings: usize,
    pub completed: usize,
    pub origin: (i32, i32),
    pub end: (i32, i32),
    ids: BTreeMap<i32, i32>,
    base: f64,
    preset: Preset,
}

pub(crate) struct Index {
    pub layout: Layout,
    furniture: std::vec::IntoIter<Furni>,
    names: BTreeMap<String, usize>,
}

impl Index {
    pub fn new(mut furniture: Vec<Furni>, area: Option<Area>) -> Result<Self, String> {
        let total = furniture.len();
        furniture.retain(|f| {
            !f.id.on_wall && area.is_none_or(|a| f.tile.is_some_and(|t| a.contains(t)))
        });
        if furniture.is_empty() {
            if area.is_some() {
                return Err(
                    "No floor furniture is anchored in that area. Select another area.".into(),
                );
            }
            return Err("No floor furniture found. Wait for the room to load.".into());
        }
        let mut layout = Layout {
            area,
            walls: if area.is_some() {
                0
            } else {
                total - furniture.len()
            },
            origin: (i32::MAX, i32::MAX),
            ..Layout::default()
        };
        for f in &furniture {
            let Some(Tile { x, y }) = f.tile else {
                return Err(format!("Missing tile for room ID {}", f.id.number));
            };
            if x < 0
                || y < 0
                || x >= 1024
                || y >= 1024
                || !f.height.is_finite()
                || f.class.code.is_empty()
            {
                return Err(format!(
                    "Room ID {} is missing a class or valid location. Wait for loading to finish.",
                    f.id.number
                ));
            }
            layout.origin.0 = layout.origin.0.min(x);
            layout.origin.1 = layout.origin.1.min(y);
            layout.end.0 = layout.end.0.max(x);
            layout.end.1 = layout.end.1.max(y);
        }
        // Empty border tiles are meaningful when a builder picked the extent.
        // The same bounds drive floor-height scanning and WIRED snapshots.
        if let Some(area) = area {
            layout.origin = (area.min.x, area.min.y);
            layout.end = (area.max.x, area.max.y);
        }
        // Keep stacked pieces in a deterministic order, including equal heights.
        furniture.sort_unstable_by(|a, b| {
            let key = |f: &Furni| f.tile.map(|t| (t.x, t.y));
            key(a)
                .cmp(&key(b))
                .then_with(|| a.height.total_cmp(&b.height))
                .then_with(|| a.id.number.cmp(&b.id.number))
        });
        Ok(Self {
            layout,
            furniture: furniture.into_iter(),
            names: BTreeMap::new(),
        })
    }

    pub fn process(&mut self, details: &Details) -> Result<bool, String> {
        let layout = &mut self.layout;
        // Per-class naming and variable length strings can cost significantly
        // more than a room of identical furniture. Bound the work per event.
        for f in self.furniture.by_ref().take(384) {
            let live = f.id.number;
            let id = (layout.ids.len() + 1) as i32;
            if layout.ids.insert(live, id).is_some() {
                return Err(format!(
                    "Duplicate room ID {live}. Re-enter the room and retry."
                ));
            }
            let tile = f.tile.expect("validated");
            let code = f.class.code;
            let index = self.names.entry(code.clone()).or_default();
            let name = format!("{code}[{index}]");
            *index += 1;
            let mut state = None;
            if let Some(kind) = Kind::from_code(&code) {
                layout.boxes.push(BoxRef {
                    live,
                    kind,
                    class: code.clone(),
                });
            } else {
                let detail = details.get(&live);
                // The SDK exposes state but not usagePolicy on a Furni. Entry
                // messages supply it. When loaded mid-room, avoid guessing
                // whether "0" on a static object is meaningful.
                if f.state >= 0 && detail.map_or(f.state != 0, |d| d.usage_policy >= 1) {
                    state = Some(f.state.to_string());
                }
                if detail.is_none() {
                    layout.missing_details += 1;
                }
                if let Some(d) = detail {
                    let v = &d.values;
                    if code == "ads_background" {
                        if let Some(url) = v.get("imageUrl") {
                            let offset = |key: &str| v.get(key).map(String::as_str).unwrap_or("0");
                            layout.preset.ads.push(json!({"furniId":id, "imageUrl":url,
                                "offsetX":offset("offsetX"),"offsetY":offset("offsetY"),"offsetZ":offset("offsetZ")}));
                        }
                    } else if code.contains("recolorable")
                        && let (Some(r), Some(g), Some(b)) = (v.get("r"), v.get("g"), v.get("b"))
                    {
                        layout
                            .preset
                            .recolorables
                            .push(json!({"furniId":id,"red":r,"green":g,"blue":b}));
                    }
                }
            }
            layout.preset.furni.push(Place {
                id,
                class_name: code,
                name,
                rotation: f.direction as u8,
                state,
                location: Location {
                    x: tile.x - layout.origin.0,
                    y: tile.y - layout.origin.1,
                    z: f.height,
                },
            });
        }
        Ok(self.furniture.len() == 0)
    }
}

impl Layout {
    #[cfg(test)]
    pub fn new(furniture: Vec<Furni>, details: &Details) -> Result<Self, String> {
        let mut index = Index::new(furniture, None)?;
        while !index.process(details)? {}
        Ok(index.layout)
    }

    pub fn floor_count(&self) -> usize {
        self.preset.furni.len()
    }

    pub fn set_base(&mut self, z: f32) {
        self.base = f64::from(z);
        for f in &mut self.preset.furni {
            f.location.z -= z;
        }
    }

    pub fn variables(&mut self) -> &mut BTreeMap<String, String> {
        &mut self.preset.wired.variables_map
    }

    pub fn next(&self) -> Option<&BoxRef> {
        self.boxes.get(self.completed)
    }

    pub fn add(&mut self, def: Definition) -> Result<(), String> {
        let b = self.next().ok_or("Unexpected WIRED definition")?;
        if b.live != def.id {
            return Err(format!("Expected {b}, got room ID {}", def.id));
        }
        let kind = b.kind;
        let wired_id = self.ids[&def.id];
        let (config, bindings, omitted_bindings) = bindings::extract(
            &b.class,
            wired_id,
            &def.config,
            &self.ids,
            self.origin,
            self.base,
        )
        .map_err(|why| format!("{b} • {why}"))?;
        let mut missing = 0;
        let mut mapped = |ids: Vec<i32>| -> Vec<i32> {
            ids.into_iter()
                .filter_map(|id| {
                    let found = self.ids.get(&id).copied();
                    if found.is_none() {
                        missing += 1
                    }
                    found
                })
                .collect()
        };
        let local = !matches!(b.class.as_str(), "wf_var_reference" | "wf_var_context");
        let w = &mut self.preset.wired;
        for (name, id) in def.variables {
            w.variables_map.entry(name).or_insert(id);
        }
        let variable_id = (kind == Kind::Variable).then(|| {
            if (def.variable_id.is_empty() || def.variable_id == "0") && local {
                w.variables_map.get(&config).cloned().unwrap_or_default()
            } else {
                def.variable_id
            }
        });
        // Keep source slot lengths verbatim. In particular an OR add-on can
        // select conditions with items while having zero furniture sources.
        let row = Row {
            wired_id,
            config,
            items: mapped(def.items),
            second_items: mapped(def.second_items),
            options: def.options,
            variable_ids: def.variable_ids,
            furni_sources: def.furni_sources,
            user_sources: def.user_sources,
            variable_id,
            delay: (kind == Kind::Effect).then_some(def.delay),
            quantifier: (kind == Kind::Condition).then_some(def.quantifier),
            filter: (kind == Kind::Selector).then_some(def.filter),
            inverse: (kind == Kind::Selector).then_some(def.inverse),
        };
        match kind {
            Kind::Effect => &mut w.effects,
            Kind::Trigger => &mut w.triggers,
            Kind::Variable => &mut w.variables,
            Kind::Selector => &mut w.selectors,
            Kind::Addon => &mut w.addons,
            Kind::Condition => &mut w.conditions,
        }
        .push(row);
        self.omitted_links += missing;
        self.omitted_bindings += omitted_bindings;
        self.preset.bindings.extend(bindings);
        self.completed += 1;
        Ok(())
    }

    pub fn encode(&self) -> Result<Vec<u8>, String> {
        if self.completed != self.boxes.len() {
            return Err("WIRED export is incomplete.".into());
        }
        serde_json::to_vec(&self.preset).map_err(|e| e.to_string())
    }
}
