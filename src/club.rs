//! Discover single-item Builders Club loans from the current hotel.
//! The SDK's Shop.ask_pages/ask_offers always query NORMAL. The separate
//! warehouse uses the same CatalogIndex/CatalogPage events with BUILDERS_CLUB.
//! Public offer hints only locate pages. This module never purchases
//! anything and does not suppress any native catalog or membership dialogs.
use plugins::prelude::{Clock, Duration, Incoming, Outgoing, PacketIn};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
mod cache;

const WAREHOUSE: &str = "BUILDERS_CLUB";
const WAIT: Duration = Duration::from_secs(6);
const REPEAT: Duration = Duration::from_secs(60);

// The SDK exposes a class code, but no numeric floor type. Take only the
// code, floor type and BC offer hint from public furnidata. A BC offer ID
// can belong to multiple classes. The live floor product disambiguates it.
#[derive(Default)]
struct Lookup {
    by_type: BTreeMap<i32, (&'static str, i32)>,
    mapped: BTreeSet<&'static str>,
    hints: BTreeSet<i32>,
}

impl Lookup {
    fn for_classes(wanted: &BTreeSet<String>) -> Self {
        let mut table = Self::default();
        for line in include_str!("warehouse.tsv").lines() {
            let Some((code, numbers)) = line.split_once('\t') else {
                continue;
            };
            if !wanted.contains(code) {
                continue;
            }
            let Some((kind, offer)) = numbers.split_once('\t') else {
                continue;
            };
            let (Ok(kind), Ok(offer)) = (kind.parse(), offer.parse()) else {
                continue;
            };
            table.by_type.insert(kind, (code, offer));
            table.mapped.insert(code);
            table.hints.insert(offer);
            if table.mapped.len() == wanted.len() {
                break;
            }
        }
        table
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Offer {
    pub page_id: i32,
    pub offer_id: i32,
    pub extra: String,
    pub class: String,
}

#[derive(Default)]
enum Scan {
    #[default]
    Idle,
    Start,
    Cached(Duration),
    Index(Duration),
    Next,
    Page(i32, Duration),
    Failed(String),
}

#[derive(Default)]
pub(crate) struct Club {
    scan: Scan,
    cache: cache::Cache,
    lookup: Lookup,
    wanted: BTreeSet<String>,
    offers: BTreeMap<String, Offer>,
    pages: VecDeque<i32>,
    total: usize,
    skipped: usize,
    limit: Option<i32>,
    count: Option<i32>,
    reusable_until: Option<Duration>,
}

impl Club {
    pub fn begin(&mut self, mut wanted: BTreeSet<String>) {
        self.cancel();
        self.forget_usage();
        if !wanted.is_empty() {
            self.cache.take_matches(&mut wanted, &mut self.offers);
            if !wanted.is_empty() {
                self.lookup = Lookup::for_classes(&wanted);
            }
            self.wanted = wanted;
            self.scan = Scan::Start;
        }
    }

    pub fn invalidate(&mut self) {
        self.cancel();
        self.forget_usage();
        self.cache.clear();
    }

    pub fn forget_usage(&mut self) {
        self.count = None;
        self.reusable_until = None;
    }

    // Only the same prepared save can use this fast path. Explicit refresh,
    // edited saves, unknown offers and an expired allowance use begin().
    pub fn reuse(&mut self, wanted: &BTreeSet<String>) -> bool {
        if self
            .reusable_until
            .is_none_or(|end| Clock.open_for() >= end)
            || (self.limit.is_some() && self.count.is_none())
        {
            return false;
        }
        let mut missing = wanted.clone();
        self.cache.take_matches(&mut missing, &mut self.offers);
        missing.is_empty()
    }

    pub fn start_loans(&mut self, permanent: usize) -> Option<i32> {
        // A stopped or interrupted job must refresh usage on the next paste.
        self.reusable_until = None;
        self.count.map(|n| n.saturating_add(permanent as i32))
    }

    pub fn finished_loans(&mut self, estimate: Option<i32>) {
        // Count broadcasts can arrive before placement acknowledgements.
        // Never charge the same loan twice or count a returned spare.
        self.count = self.count.max(estimate);
        self.reusable_until = Some(Clock.open_for() + REPEAT);
    }

    pub fn cancel(&mut self) {
        self.lookup = Lookup::default();
        self.pages.clear();
        self.wanted.clear();
        self.offers.clear();
        self.total = 0;
        self.skipped = 0;
        self.scan = Scan::Idle;
    }

    pub fn offer(&self, code: &str) -> Option<&Offer> {
        self.offers.get(code)
    }

    /// Limit is announced at login. QueryFurniCount only returns usage, so an
    /// installation started mid-session may not know the remaining allowance.
    pub fn remaining(&self) -> Option<usize> {
        let count = self.count?;
        if count < 0 {
            return Some(0);
        }
        Some((self.limit? - count).max(0) as usize)
    }

    pub fn status(&self) -> String {
        match &self.scan {
            Scan::Start | Scan::Cached(_) if self.wanted.is_empty() => {
                "Checking your BC allowance...".into()
            }
            Scan::Start | Scan::Index(_) => "Checking Builders' Club...".into(),
            Scan::Failed(error) => error.clone(),
            Scan::Idle if self.total == 0 => "Using saved BC offers.".into(),
            _ => format!(
                "BC page {} of {}. Found {} of {} items{}.",
                self.total - self.pages.len(),
                self.total,
                self.offers.len(),
                self.offers.len() + self.wanted.len(),
                if self.skipped > 0 {
                    format!(", {} pages skipped", self.skipped)
                } else {
                    String::new()
                }
            ),
        }
    }

    /// Called once per plugin tick. Only one page at a time is outstanding.
    pub fn step(&mut self, now: Duration) -> Result<bool, String> {
        match &self.scan {
            Scan::Idle => return Ok(true),
            Scan::Start => {
                Outgoing::BuildersClubQueryFurniCount.send(());
                if self.wanted.is_empty() {
                    self.scan = Scan::Cached(now + Duration::from_secs(2));
                } else {
                    self.scan = Scan::Index(now + WAIT);
                    Outgoing::GetCatalogIndex.send(WAREHOUSE);
                }
            }
            Scan::Cached(deadline) if self.count.is_some() || now >= *deadline => {
                self.reusable_until = Some(now + REPEAT);
                self.scan = Scan::Idle;
                return Ok(true);
            }
            Scan::Index(deadline) if now >= *deadline => {
                return Err(
                    "Builders Club catalog did not respond. Retry or use inventory.".into(),
                );
            }
            Scan::Next => {
                if self.wanted.is_empty() || self.pages.is_empty() {
                    if self.total == 0 {
                        return Err("Builders' Club returned no warehouse pages.".into());
                    }
                    self.cache.remember(
                        &self.offers,
                        &self.wanted,
                        self.pages.is_empty() && self.skipped == 0,
                    );
                    self.reusable_until = Some(now + REPEAT);
                    self.scan = Scan::Idle;
                    return Ok(true);
                }
                let id = self.pages[0];
                self.scan = Scan::Page(id, now + WAIT);
                Outgoing::GetCatalogPage.send((id, -1_i32, WAREHOUSE));
            }
            Scan::Page(id, deadline) if now >= *deadline => {
                if self.pages.len() <= 1 || self.skipped >= 2 {
                    return Err(format!(
                        "Builders' Club page {id} timed out. Refresh to try again."
                    ));
                }
                self.skip_page();
            }
            Scan::Failed(why) => return Err(why.clone()),
            _ => {}
        }
        Ok(false)
    }

    fn skip_page(&mut self) {
        self.skipped += 1;
        self.pages.pop_front();
        self.scan = Scan::Next;
    }

    pub fn receive(&mut self, packet: &PacketIn) {
        match packet.name {
            Incoming::BuildersClubSubscriptionStatus => {
                if let Some((_, limit, _)) = packet.read::<(i32, i32, i32)>() {
                    self.limit = Some(limit.max(0));
                }
            }
            Incoming::BuildersClubFurniCount => {
                if let Some(count) = packet.read::<i32>() {
                    self.count = Some(count)
                }
            }
            Incoming::CatalogIndex if matches!(self.scan, Scan::Index(_)) => {
                // Index type is the final field. Ignore the ordinary shop.
                if !packet.body.ends_with(WAREHOUSE.as_bytes()) {
                    return;
                }
                if let Some(pages) = warehouse_pages(&packet.body, &self.lookup.hints) {
                    self.total = pages.len();
                    self.pages = pages;
                    self.scan = Scan::Next;
                } else {
                    self.scan = Scan::Failed("Cannot read the Builders Club catalog index.".into())
                }
            }
            Incoming::CatalogPage => {
                let Scan::Page(page, _) = self.scan else {
                    return;
                };
                let mut body = Bytes(&packet.body);
                if body.int() != Some(page) || body.text() != Some(WAREHOUSE) {
                    return;
                }
                let Some(found) = body.offers(page, &self.wanted, &self.lookup) else {
                    if self.pages.len() > 1 {
                        self.skip_page();
                    } else {
                        self.scan = Scan::Failed(format!("Cannot read Builders Club page {page}."));
                    }
                    return;
                };
                for offer in found {
                    if self.wanted.remove(&offer.class) {
                        self.offers.insert(offer.class.clone(), offer);
                    }
                }
                self.pages.pop_front();
                self.scan = Scan::Next;
            }
            _ => {}
        }
    }
}

// Catalog pages can be large. Borrow strings and skip unused document data
// instead of materializing a shop model inside the plugin's Wasm budget.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn cut(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }
    fn int(&mut self) -> Option<i32> {
        Some(i32::from_be_bytes(self.cut(4)?.try_into().ok()?))
    }
    fn flag(&mut self) -> Option<bool> {
        Some(self.cut(1)?[0] != 0)
    }
    fn text(&mut self) -> Option<&'a str> {
        let n = u16::from_be_bytes(self.cut(2)?.try_into().ok()?) as usize;
        std::str::from_utf8(self.cut(n)?).ok()
    }
    fn count(&mut self, minimum: usize) -> Option<usize> {
        let n = usize::try_from(self.int()?).ok()?;
        (n <= self.0.len() / minimum).then_some(n)
    }
    fn node(&mut self, depth: u32, hints: &BTreeSet<i32>, pages: &mut [Vec<i32>; 4]) -> Option<()> {
        if depth > 64 {
            return None;
        }
        let visible = self.flag()?;
        self.int()?; // icon
        let id = self.int()?;
        self.text()?; // page code
        self.text()?; // displayed title
        let offers = self.count(4)?;
        let mut relevant = false;
        for _ in 0..offers {
            relevant |= hints.contains(&self.int()?);
        }
        let children = self.count(21)?;
        // The native warehouse searches visible pages first, including
        // hidden listings for a requested product. A leaf without offer IDs
        // can still supply products in its page response.
        if id > 0 {
            match (relevant, visible) {
                (true, true) => pages[0].push(id),
                (true, false) => pages[1].push(id),
                (_, true) if offers > 0 => pages[2].push(id),
                (_, true) if children == 0 => pages[3].push(id),
                _ => {}
            }
        }
        for _ in 0..children {
            self.node(depth + 1, hints, pages)?
        }
        Some(())
    }
    fn strings(&mut self) -> Option<()> {
        for _ in 0..self.count(2)? {
            self.text()?;
        }
        Some(())
    }
    fn offers(
        &mut self,
        page_id: i32,
        wanted: &BTreeSet<String>,
        lookup: &Lookup,
    ) -> Option<Vec<Offer>> {
        self.text()?; // page layout
        self.strings()?; // images
        self.strings()?; // captions
        let mut found = Vec::new();
        for _ in 0..self.count(36)? {
            let offer_id = self.int()?;
            let label = self.text()?;
            let rent = self.flag()?;
            let credits = self.int()?;
            let points = self.int()?;
            self.int()?; // points currency
            let silver = self.int()?;
            self.flag()?; // giftable
            let count = self.count(5)?;
            let mut floor = None;
            let mut products = 0;
            for _ in 0..count {
                let kind = self.text()?;
                if kind == "b" {
                    self.text()?;
                    continue;
                }
                let type_id = self.int()?;
                let extra = self.text()?;
                let amount = self.int()?;
                let limited = self.flag()?;
                if limited {
                    self.cut(8)?;
                }
                products += 1;
                if kind == "s" && type_id > 0 && amount == 1 && !limited {
                    floor = Some((type_id, extra));
                }
            }
            self.int()?; // club level
            self.cut(2)?; // bundle allowed, reserved
            self.text()?; // preview
            let Some((type_id, extra)) = floor else {
                continue;
            };
            if products != 1 || offer_id <= 0 || rent || extra.len() + 23 > (16 << 10) {
                continue;
            }
            // Some BC listings also carry normal shop prices. Accept those
            // only when BOTH the BC offer and the floor type agree. The
            // only outgoing operation is BuildersClubPlaceRoomItem.
            let free = credits == 0 && points == 0 && silver == 0;
            let class = match lookup.by_type.get(&type_id) {
                Some(&(code, hint)) if free || offer_id == hint => code,
                None if free && !lookup.mapped.contains(label) => label,
                _ => continue,
            };
            if wanted.contains(class) {
                found.push(Offer {
                    page_id,
                    offer_id,
                    class: class.into(),
                    extra: extra.into(),
                });
            }
        }
        self.int()?; // eagerly selected offer
        self.flag()?; // season currency
        // Optional front-page promotional links are irrelevant to borrowing.
        Some(found)
    }
}

fn warehouse_pages(body: &[u8], hints: &BTreeSet<i32>) -> Option<VecDeque<i32>> {
    let mut r = Bytes(body);
    let mut pages = Default::default();
    r.node(0, hints, &mut pages)?;
    r.flag()?;
    if r.text() != Some(WAREHOUSE) || !r.0.is_empty() {
        return None;
    }
    let mut seen = BTreeSet::new();
    Some(
        pages
            .into_iter()
            .flatten()
            .filter(|id| seen.insert(*id))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preset::{Location, Place, Preset};
    use crate::supply::{Options, Source, Stock, Supply};
    use plugins::packets::Write;
    use plugins::prelude::{FurniClass, Furniture, OwnedFurni};
    use plugins::testing::Client;

    fn event(name: Incoming, fields: impl Write) -> PacketIn {
        let mut bytes = vec![];
        fields.write(&mut bytes);
        PacketIn::new(name, bytes)
    }

    fn index(kind: &str) -> PacketIn {
        let mut body = vec![];
        (false, 0, -1, "root", "", 0, 4).write(&mut body);
        (false, 0, 6, "hidden", "", vec![2], 0).write(&mut body);
        (true, 0, 7, "front", "", 0, 0).write(&mut body);
        (true, 0, 8, "floor", "", vec![3, 4], 0).write(&mut body);
        (true, 0, 8, "duplicate", "", vec![3, 4], 0).write(&mut body);
        (false, kind).write(&mut body);
        PacketIn::new(Incoming::CatalogIndex, body)
    }

    fn page(id: i32, kind: &str) -> PacketIn {
        let mut body = vec![];
        (id, kind, "default_3x3", vec!["image"], vec!["caption"], 11).write(&mut body);
        for n in 1..=11 {
            let code = if n == 10 { "chair" } else { "chair*4" };
            (
                n,
                code,
                n == 1,
                i32::from(n == 2),
                i32::from(n == 3),
                5,
                i32::from(n == 4),
                false,
            )
                .write(&mut body);
            let products = if n == 5 { 2 } else { 1 };
            products.write(&mut body);
            for _ in 0..products {
                if n == 6 {
                    ("b", "badge").write(&mut body);
                    continue;
                }
                let product = if n == 7 { "i" } else { "s" };
                let quantity = if n == 8 { 2 } else { 1 };
                (product, 301, "variant", quantity, n == 9).write(&mut body);
                if n == 9 {
                    (100, 50).write(&mut body);
                }
            }
            (0, false, false, "").write(&mut body);
        }
        (-1, false).write(&mut body);
        PacketIn::new(Incoming::CatalogPage, body)
    }

    #[test]
    fn only_matching_free_single_floor_offer_in_the_warehouse_is_used() {
        let client = Client::with(crate::RoomPresets::default());
        let mut club = Club::default();
        club.begin(BTreeSet::from(["chair*4".to_owned()]));
        assert!(!club.step(Duration::ZERO).unwrap());
        assert!(client.did(|| Outgoing::BuildersClubQueryFurniCount.send(())));
        assert!(client.did(|| Outgoing::GetCatalogIndex.send("BUILDERS_CLUB")));
        club.receive(&index("NORMAL"));
        assert!(matches!(club.scan, Scan::Index(_)));
        club.receive(&index(WAREHOUSE));
        assert_eq!(club.total, 2);
        assert!(!club.step(Duration::ZERO).unwrap());
        assert!(client.did(|| Outgoing::GetCatalogPage.send((8, -1, "BUILDERS_CLUB"))));
        club.receive(&page(7, WAREHOUSE));
        club.receive(&page(8, "NORMAL"));
        assert!(matches!(club.scan, Scan::Page(8, _)));
        club.receive(&page(8, WAREHOUSE));
        assert!(club.step(Duration::ZERO).unwrap());
        assert_eq!(
            club.offer("chair*4"),
            Some(&Offer {
                page_id: 8,
                offer_id: 11,
                class: "chair*4".into(),
                extra: "variant".into(),
            })
        );
        assert!(club.offer("chair").is_none());
    }

    #[test]
    fn repeat_paste_uses_saved_offers_and_charges_the_confirmed_loan_once() {
        use crate::RoomPresets;
        use plugins::prelude::{Camera, Cancel, Furni, FurniAdded, Wired, Zoom};
        let json =
            serde_json::json!({"furni":[{"id":1,"className":"chair*4","location":{"x":0,"y":0}}]});
        let mut c = Client::with(RoomPresets {
            source: "Builders' Club only".into(),
            stacking: crate::supply::NATURAL.into(),
            latest: json.to_string().into_bytes(),
            ..Default::default()
        });
        c.room_is_mine();
        c.when(|| Wired.can_edit(), true);
        c.when(|| Camera.zoom(), Zoom::Normal);
        c.when(|| Camera.is_mirrored(), false);
        let class = FurniClass {
            code: "chair*4".to_owned(),
            width: 1,
            length: 1,
            ..Default::default()
        };
        c.when(|| Furniture.class_named("chair*4"), Some(class.clone()));
        crate::import_tests::mock_preview(&mut c, &json, (3, 4), 0.);
        let tick = Duration::from_secs(1);
        c.open(RoomPresets::PANEL).tab("Paste").click("Last copy");
        c.wait(Duration::from_secs(3));
        assert!(c.did(|| Outgoing::GetCatalogIndex.send(WAREHOUSE)));
        c.happens(event(Incoming::BuildersClubSubscriptionStatus, (10, 10, 0)));
        c.happens(event(Incoming::BuildersClubFurniCount, 8));
        c.happens(index(WAREHOUSE));
        c.wait(tick);
        c.happens(page(8, WAREHOUSE));
        c.wait(tick);
        assert!(c.click_tile((3, 4)).is_cancelled());
        c.wait(tick);
        c.open(RoomPresets::PANEL).click("Paste here");
        assert!(c.question().is_none());
        c.wait(tick);
        assert!(
            c.did(|| Outgoing::BuildersClubPlaceRoomItem.send((8, 11, "variant", 3, 4, 0, false)))
        );
        let chair = Furni {
            id: (i32::MAX - 100).into(),
            class,
            tile: Some((3, 4).into()),
            ..Default::default()
        };
        c.when(|| Furniture.with_id(chair.id), Some(chair.clone()));
        c.happens(event(Incoming::BuildersClubFurniCount, 9));
        c.happens(FurniAdded { furni: chair });
        c.wait(tick);
        let story = c.open(RoomPresets::PANEL).story();
        assert!(story.contains("Paste complete"), "{story}");
        assert_eq!(c.plugin().club.remaining(), Some(1));
        c.open(RoomPresets::PANEL).click("Back");
        c.forget();
        c.open(RoomPresets::PANEL).tab("Paste").click("Last copy");
        let story = c.open(RoomPresets::PANEL).story();
        assert!(
            story.contains("Paste preview") && story.contains("1 from BC"),
            "{story}"
        );
        assert!(!c.done().iter().any(|s| s.contains("Packets.send")));
        c.happens(event(Incoming::BuildersClubFurniCount, 10));
        c.click_tile((3, 4));
        c.wait(tick);
        c.open(RoomPresets::PANEL).click("Paste here");
        c.wait(tick);
        assert!(c.open(RoomPresets::PANEL).shows("capacity changed"));
        assert!(!c.done().iter().any(|s| s.contains("Packets.send")));
    }

    #[test]
    fn short_lived_usage_is_retired_by_a_new_loan_and_expires() {
        let mut c = Client::with(crate::RoomPresets::default());
        let mut club = Club {
            count: Some(4),
            limit: Some(9),
            ..Default::default()
        };
        let codes = BTreeSet::from(["chair*4".to_owned()]);
        club.begin(codes.clone());
        club.step(Duration::ZERO).unwrap();
        club.receive(&event(Incoming::BuildersClubFurniCount, 4));
        club.receive(&index(WAREHOUSE));
        club.step(Duration::ZERO).unwrap();
        club.receive(&page(8, WAREHOUSE));
        assert!(club.step(Duration::ZERO).unwrap());
        let estimate = club.start_loans(2);
        club.cancel();
        assert!(!club.reuse(&codes));
        club.finished_loans(estimate);
        assert_eq!(club.remaining(), Some(3));
        assert!(club.reuse(&codes));
        club.cancel();
        c.wait(REPEAT + Duration::from_secs(1));
        assert!(!club.reuse(&codes));
    }

    #[test]
    fn cached_offers_survive_cancel_and_restart_but_capacity_is_live_and_hotels_are_separate() {
        use plugins::prelude::{Clock, Hotel, HotelName};
        let mut c = Client::with(crate::RoomPresets::default());
        let mut club = Club::default();
        let chair = || BTreeSet::from(["chair*4".to_owned()]);
        let now = Clock.seconds();
        club.begin(chair());
        club.step(Duration::ZERO).unwrap();
        club.receive(&index(WAREHOUSE));
        club.step(Duration::ZERO).unwrap();
        club.receive(&page(8, WAREHOUSE));
        assert!(club.step(Duration::ZERO).unwrap());
        club.cancel();
        for restart in [false, true] {
            if restart {
                club = Club::default();
            }
            c.forget();
            club.begin(chair());
            assert_eq!(club.offer("chair*4").unwrap().offer_id, 11);
            assert!(!club.step(Duration::ZERO).unwrap());
            assert!(c.did(|| Outgoing::BuildersClubQueryFurniCount.send(())));
            assert!(!c.did(|| Outgoing::GetCatalogIndex.send(WAREHOUSE)));
            club.receive(&event(Incoming::BuildersClubFurniCount, 8));
            assert!(club.step(Duration::from_secs(1)).unwrap());
            assert!(!c.done().iter().any(|line| line.contains("GetCatalogPage")));
        }
        c.when(|| Hotel.name(), Some(HotelName::Fr));
        club.begin(chair());
        assert!(club.offer("chair*4").is_none());
        c.when(|| Hotel.name(), Some(HotelName::Com));
        club.begin(chair());
        assert!(club.offer("chair*4").is_some());
        c.when(|| Clock.seconds(), now + 6 * 3600);
        club.begin(chair());
        assert!(club.offer("chair*4").is_none());
        c.when(|| Clock.seconds(), now);
        club.invalidate();
        let mut next = Club::default();
        next.begin(chair());
        assert!(next.offer("chair*4").is_none());
    }

    #[test]
    fn complete_misses_are_short_lived_and_partial_scans_never_hide_misses() {
        use plugins::prelude::Clock;
        let mut c = Client::with(crate::RoomPresets::default());
        let mut club = Club::default();
        let codes = || BTreeSet::from(["unknown".into()]);
        let current = Clock.seconds();
        club.begin(codes());
        club.cache.remember(&club.offers, &club.wanted, false);
        club.begin(codes());
        assert_eq!(club.wanted, codes());
        club.cache.remember(&club.offers, &club.wanted, true);
        club.begin(codes());
        assert!(club.wanted.is_empty());
        assert!(club.offers.is_empty());
        c.when(|| Clock.seconds(), current + 601);
        club.begin(codes());
        assert_eq!(club.wanted, codes());
    }

    #[test]
    fn numeric_product_wins_over_labels_and_shared_offer_numbers() {
        let wanted = BTreeSet::from([
            "xmas_c16_fireplace".into(),
            "xmas_c16_sofa".into(),
            "wf_trg_ui_input".into(),
        ]);
        let lookup = Lookup::for_classes(&wanted);
        assert_eq!(lookup.hints, BTreeSet::from([19074, 35666]));
        let mut bytes = vec![];
        ("default_3x3", 0, 0, 4).write(&mut bytes);
        for (offer, kind, credits, label) in [
            (35666, 12104, 0, "wf_trg_ui_input"), // unrelated product using the expected label
            (19074, 9248, 0, "xmas_c16_fireplace"), // ambiguous offer, only the sofa
            (99999, 19688, 5, "wf_trg_ui_input"), // priced offer with wrong BC id
            (35666, 19688, 5, "warehouse.wired.001"), // same BC and type IDs
        ] {
            (offer, label, false, credits, 0, 0, 0, false).write(&mut bytes);
            1_i32.write(&mut bytes);
            ("s", kind, "extra", 1, false).write(&mut bytes);
            (0, false, false, "").write(&mut bytes);
        }
        (-1, false).write(&mut bytes);
        let matches = Bytes(&bytes).offers(4, &wanted, &lookup).unwrap();
        assert_eq!(matches.len(), 2);
        assert_eq!(matches[0].class, "xmas_c16_sofa");
        assert_eq!(matches[1].class, "wf_trg_ui_input");
        assert_eq!(matches[1].offer_id, 35666);
        assert_eq!(matches[1].extra, "extra");
    }

    #[test]
    fn targeted_pages_come_first_and_capacity_is_refreshed_for_a_new_scan() {
        let all = warehouse_pages(&index(WAREHOUSE).body, &BTreeSet::from([2])).unwrap();
        assert_eq!(all, [6, 8, 7]);
        let client = Client::with(crate::RoomPresets::default());
        let mut club = Club {
            count: Some(5),
            limit: Some(5),
            ..Default::default()
        };
        assert_eq!(club.remaining(), Some(0));
        club.begin(BTreeSet::from(["wf_act_change_var_val".into()]));
        assert_eq!(club.remaining(), None);
        club.step(Duration::ZERO).unwrap();
        club.receive(&event(Incoming::BuildersClubFurniCount, 5));
        club.receive(&index(WAREHOUSE));
        club.step(Duration::ZERO).unwrap();
        assert!(client.did(|| Outgoing::GetCatalogPage.send((8, -1, "BUILDERS_CLUB"))));
    }

    #[test]
    fn membership_capacity_uses_the_current_limit_and_handles_unavailability() {
        let mut club = Club::default();
        club.receive(&event(Incoming::BuildersClubFurniCount, 15));
        assert_eq!(club.remaining(), None);
        club.receive(&event(
            Incoming::BuildersClubSubscriptionStatus,
            (3600, 20, 200, 7200),
        ));
        assert_eq!(club.remaining(), Some(5));
        for count in [20, 21, -1] {
            club.receive(&event(Incoming::BuildersClubFurniCount, count));
            assert_eq!(club.remaining(), Some(0));
        }
    }

    #[test]
    fn malformed_catalog_or_timeout_never_assigns_a_loan() {
        assert!(warehouse_pages(&index(WAREHOUSE).body[..10], &BTreeSet::new()).is_none());
        let mut club = Club {
            scan: Scan::Page(8, WAIT),
            wanted: BTreeSet::from(["chair*4".into()]),
            ..Default::default()
        };
        let mut malformed = page(8, WAREHOUSE);
        malformed.body.pop();
        club.receive(&malformed);
        assert!(club.step(Duration::ZERO).is_err());
        assert!(club.offers.is_empty());
        club.scan = Scan::Page(8, WAIT);
        assert!(club.step(WAIT).is_err());
        club.cancel();
        club.receive(&page(8, WAREHOUSE));
        assert!(club.offers.is_empty());
    }

    fn stock_fixture(
        codes: &[&str],
        capacity: i32,
    ) -> (Client<crate::RoomPresets>, Club, Preset, Vec<OwnedFurni>) {
        let mut client = Client::with(crate::RoomPresets::default());
        let mut club = Club {
            count: Some(5),
            limit: Some(5 + capacity),
            ..Default::default()
        };
        let mut preset = Preset::default();
        let mut inventory = Vec::new();
        for (index, &code) in codes.iter().enumerate() {
            let id = index as i32 + 1;
            let class = FurniClass {
                code: code.into(),
                ..Default::default()
            };
            client.when(|| Furniture.class_named(code), Some(class.clone()));
            club.offers.insert(
                code.into(),
                Offer {
                    page_id: 8,
                    offer_id: id + 50,
                    class: code.into(),
                    extra: String::new(),
                },
            );
            preset.furni.push(Place {
                id,
                class_name: code.into(),
                name: String::new(),
                rotation: 0,
                location: Location {
                    x: id - 1,
                    y: 0,
                    z: 0.0,
                },
                state: None,
            });
            inventory.push(OwnedFurni {
                id: -id,
                class,
                ..Default::default()
            });
        }
        (client, club, preset, inventory)
    }

    #[test]
    fn partial_club_allocation_prioritizes_layout_items_over_the_spare_and_keeps_source_limits() {
        let (_client, mut club, mut preset, inventory) =
            stock_fixture(&["wf_act_toggle_state", "tile_stackmagic"], 1);
        // The helper is requested separately from the contents of the save.
        preset.furni.pop();
        let mut duplicate = preset.furni[0].clone();
        duplicate.id = 42;
        preset.furni.push(duplicate);
        let options = Options::from_settings("Builders' Club only", "Drop a spare", "1 × 1");
        let mut stock = Stock::count(&preset, options);
        stock.add(inventory);
        let failed = stock.allocate(&preset, options, &club).unwrap();
        assert!(failed.spare_missing && failed.items.is_empty());
        assert_eq!(failed.unavailable, BTreeSet::from([42]));
        assert_eq!(failed.capacity_shortage, 2);
        preset.furni.pop();
        let natural =
            Options::from_settings("Builders' Club only", "Don't use a stack tile", "1 × 1");
        stock.needed = Stock::count(&preset, natural).needed;
        let partial = stock.allocate(&preset, natural, &club).unwrap();
        assert_eq!((partial.club_count, partial.own_count), (1, 0));
        club.count = club.limit;
        let changed = stock.allocate(&preset, natural, &club).unwrap();
        assert_eq!(changed.unavailable, BTreeSet::from([1]));
    }

    #[test]
    fn all_four_source_settings_apply_preferences_and_respect_exclusive_modes() {
        let (_client, mut club, preset, inventory) = stock_fixture(&["chair", "lamp"], 2);
        for (label, mode, prefer_loans) in [
            ("Inventory only", Source::Owned, false),
            ("Prefer inventory", Source::PreferOwned, false),
            ("Prefer Builders' Club", Source::PreferClub, true),
            ("Builders' Club only", Source::Club, true),
        ] {
            let options = Options::from_settings(label, "Natural stacking", "1 × 1");
            assert_eq!(options.source, mode);
            let mut stock = Stock::count(&preset, options);
            stock.add(inventory.clone());
            assert_eq!(stock.wanted(mode).len(), if prefer_loans { 2 } else { 0 });
            let cart = stock.allocate(&preset, options, &club).unwrap();
            assert!(cart.missing.is_empty() && cart.spare.is_none());
            assert_eq!(
                (cart.own_count, cart.club_count),
                if prefer_loans { (0, 2) } else { (2, 0) }
            );
        }
        // Now a chair is only available from inventory and the lamp only from BC.
        club.offers.remove("chair");
        for source in [
            Source::Owned,
            Source::PreferOwned,
            Source::PreferClub,
            Source::Club,
        ] {
            let options = Options {
                source,
                ..Default::default()
            };
            let mut stock = Stock::count(&preset, options);
            stock.add(vec![inventory[0].clone()]);
            if source == Source::PreferOwned {
                assert_eq!(stock.wanted(source), BTreeSet::from(["lamp".into()]));
            }
            let cart = stock.allocate(&preset, options, &club).unwrap();
            match source {
                Source::Owned => assert_eq!(cart.missing, ["1 × lamp"]),
                Source::Club => assert_eq!(cart.missing, ["1 × chair"]),
                Source::PreferOwned | Source::PreferClub => {
                    assert!(cart.missing.is_empty());
                    assert!(matches!(
                        cart.items.as_slice(),
                        [Supply::Owned(_), Supply::Club(_)]
                    ));
                }
            }
        }
    }

    #[test]
    fn reserve_the_last_loan_for_a_missing_stack_tile_before_optional_loans() {
        let (_client, mut club, preset, inventory) =
            stock_fixture(&["chair", "tile_stackmagic"], 1);
        let options = Options::from_settings("Prefer Builders' Club", "Drop a spare", "1 × 1");
        let mut stock = Stock::count(&preset, options);
        assert_eq!(stock.needed["tile_stackmagic"], 2);
        stock.add(inventory.clone());
        let cart = stock.allocate(&preset, options, &club).unwrap();
        assert!(cart.missing.is_empty());
        assert_eq!((cart.own_count, cart.club_count), (2, 1));
        assert!(matches!(cart.items[0], Supply::Owned(_)));
        let tile = |s: &Supply| match s {
            Supply::Owned(item) => {
                assert_eq!(item.id, -2);
                false
            }
            Supply::Club(offer) => {
                assert_eq!(offer.class, "tile_stackmagic");
                true
            }
        };
        assert_ne!(tile(&cart.items[1]), tile(cart.spare.as_ref().unwrap()));
        // Losing that last slot must block the whole import. A duplicate
        // inventory row cannot supply the spare and the preset item twice.
        club.count = club.limit;
        let mut stock = Stock::count(&preset, options);
        let mut rows = inventory.clone();
        rows.push(inventory[1].clone());
        stock.add(rows);
        let cart = stock.allocate(&preset, options, &club).unwrap();
        assert_eq!(cart.missing, ["1 × 1 stack tile"]);
        assert!(cart.spare_missing);
        assert_eq!(cart.capacity_shortage, 1);
        assert!(cart.items.is_empty() && cart.spare.is_none());
        let options = Options::from_settings("Prefer Builders' Club", "Choose in room", "1 × 1");
        let mut stock = Stock::count(&preset, options);
        stock.add(inventory);
        let cart = stock.allocate(&preset, options, &club).unwrap();
        assert!(cart.missing.is_empty() && cart.spare.is_none());
        assert_eq!((cart.own_count, cart.club_count), (2, 0));
    }
}
