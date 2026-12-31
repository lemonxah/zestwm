use crate::{Bars, Button, Field, Kind, Live, Page, Strip};

type Change<'a> = &'a dyn Fn(&mut String);

fn in_buttons<'a>(buttons: impl IntoIterator<Item = &'a mut Button>, change: Change<'_>) {
    for button in buttons {
        change(&mut button.id);
        button.opens.iter_mut().for_each(change);
        button.sets.iter_mut().for_each(|sets| change(&mut sets.id));
    }
}

fn in_live(live: &mut Live, change: Change<'_>) {
    live.fields.values_mut().for_each(change);
    live.switches.iter_mut().for_each(change);
    let button = live.card.iter_mut().filter_map(|card| card.button.as_mut());
    in_buttons(button, change);
}

fn in_bars(bars: &mut Bars, change: Change<'_>) {
    change(&mut bars.on);
    change(&mut bars.main);
    bars.edge.iter_mut().for_each(change);
    bars.lists.iter_mut().for_each(change);
    in_live(&mut bars.live, change);
    for screen in &mut bars.screens {
        screen.monitor.opens.iter_mut().for_each(change);
        change(&mut screen.parts);
        change(&mut screen.same);
    }
}

fn in_strip(strip: &mut Strip, change: Change<'_>) {
    for id in [
        &mut strip.edge,
        &mut strip.style,
        &mut strip.high,
        &mut strip.wide,
        &mut strip.text,
        &mut strip.opacity,
    ] {
        change(id);
    }
    if let Some(look) = &mut strip.look {
        look.ids().into_iter().for_each(change);
    }
    strip.lists.iter_mut().for_each(change);
    let samples = strip.samples.values_mut();
    let pictures = samples.filter_map(|sample| sample.pictures.as_mut());
    pictures.for_each(change);
    in_buttons(&mut strip.makes, change);
}

fn in_field(field: &mut Field, change: Change<'_>) {
    change(&mut field.id);
    field.when.iter_mut().for_each(|when| change(&mut when.id));
    match &mut field.kind {
        Kind::Buttons { buttons } | Kind::Form { buttons, .. } => in_buttons(buttons, change),
        Kind::Share { holders, .. } => {
            holders.iter_mut().for_each(|one| change(&mut one.value));
        }
        Kind::Monitors {
            monitors,
            main,
            live,
            ..
        } => {
            main.iter_mut().for_each(change);
            live.iter_mut().for_each(|live| in_live(live, change));
            let opens = monitors.iter_mut().filter_map(|one| one.opens.as_mut());
            opens.for_each(change);
        }
        Kind::Windows { live } => in_live(live, change),
        Kind::File { chooser, .. } => chooser.iter_mut().for_each(change),
        _ => {}
    }
}

impl Page {
    pub fn rename(&mut self, change: Change<'_>) {
        self.picker.iter_mut().for_each(change);
        in_buttons(&mut self.buttons, change);
        self.bars.iter_mut().for_each(|bars| in_bars(bars, change));
        let strip = self.strip.iter_mut();
        strip.for_each(|strip| in_strip(strip, change));
        let undo = self.own.iter_mut().filter_map(|own| own.undo.as_mut());
        in_buttons(undo, change);
        for item in &mut self.items {
            change(&mut item.id);
            item.within.iter_mut().for_each(change);
            item.switch.iter_mut().for_each(change);
            in_buttons(&mut item.buttons, change);
        }
        let groups = self.all_groups_mut();
        let fields = groups.flat_map(|group| &mut group.fields);
        fields.for_each(|field| in_field(field, change));
    }

    fn is_plain(&self) -> bool {
        self.items.is_empty()
            && self.picker.is_none()
            && self.bars.is_none()
            && self.strip.is_none()
            && self.own.is_none()
    }

    fn take(&mut self, other: Self) {
        self.first |= other.first;
        self.last &= other.last;
        self.groups.extend(other.groups);
        self.buttons.extend(other.buttons);
        self.columns |= other.columns;
        self.note = both(self.note.take(), other.note, " ");
        self.problem = both(self.problem.take(), other.problem, "\n");
    }
}

fn both(own: Option<String>, other: Option<String>, between: &str) -> Option<String> {
    match (own, other) {
        (Some(own), Some(other)) if own != other => Some(format!("{own}{between}{other}")),
        (own, other) => own.or(other),
    }
}

pub fn joined(mut pages: Vec<Page>) -> Vec<Page> {
    pages.sort_by_key(|page| page.last);
    let mut whole: Vec<Page> = Vec::new();
    for page in pages {
        let mut known = whole.iter_mut();
        let same = known.find(|one| {
            let is_same = one.title == page.title && one.under == page.under;
            is_same && one.is_plain() && page.is_plain()
        });
        match same {
            Some(same) => same.take(page),
            None => whole.push(page),
        }
    }
    whole
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Description, Group, Input, Item, Own, PROTOCOL, Tab, Typed};
    use serde_json::json;

    fn page(title: &str, ids: &[&str]) -> Page {
        let fields = ids.iter().map(|id| Field::toggle(id, "A", true, true));
        Page::new(title, vec![Group::new("", fields.collect())])
    }

    #[test]
    fn plain_pages_with_one_title_are_one_page() {
        let list = Page {
            items: vec![Item::new("a", "A", Vec::new())],
            ..Page::new("Sound", Vec::new())
        };
        let noted = |ids: &[&str], note: &str| page("Time", ids).note(note);
        let button = Page {
            buttons: vec![Button::new("new", "Add")],
            ..page("Sound", &["volume"])
        };
        let pages = joined(vec![
            noted(&["zone"], "One."),
            button,
            noted(&["clock"], "One."),
            list,
            page("Sound", &["mute"]),
            noted(&["week"], "Two."),
        ]);
        let told: Vec<(&str, usize, usize)> = pages
            .iter()
            .map(|page| (page.title.as_str(), page.fields().count(), page.items.len()))
            .collect();
        assert_eq!(told, [("Time", 3, 0), ("Sound", 2, 0), ("Sound", 0, 1)]);
        assert_eq!(pages[0].note.as_deref(), Some("One. Two."));
        assert_eq!(pages[1].buttons.len(), 1);
    }

    #[test]
    fn a_page_can_come_after_the_others_with_its_title() {
        let last = |ids: &[&str]| Page {
            problem: Some(ids[0].into()),
            ..page("A", ids).last()
        };
        let whole = joined(vec![last(&["c"]), page("A", &["a"]), page("A", &["b"])]);
        let ids: Vec<&str> = whole[0].fields().map(|field| field.id.as_str()).collect();
        assert_eq!((ids, whole[0].last), (vec!["a", "b", "c"], false));
        let whole = joined(vec![last(&["a"]), last(&["b"])]);
        assert!(whole[0].last && whole.len() == 1);
        assert_eq!(whole[0].problem.as_deref(), Some("a\nb"));
    }

    #[test]
    fn pages_under_one_name_are_one_entry() {
        let under = |title: &str, name: &str| page(title, &[]).under(name);
        let whole = joined(vec![
            page("Look", &["a"]),
            under("Look", "Bar"),
            under("Parts", "Bar"),
            page("Sound", &["b"]),
            under("One", "Other"),
        ]);
        let description = Description {
            protocol: PROTOCOL,
            problem: None,
            pages: whole,
        };
        let entries: Vec<_> = description.entries().collect();
        assert_eq!(entries, [0..1, 1..3, 3..4, 4..5]);
        assert_eq!(description.beside(2), 1..3);
        let names = description.pages.iter().map(Page::entry);
        assert_eq!(
            names.collect::<Vec<_>>(),
            ["Look", "Bar", "Bar", "Sound", "Other"]
        );
    }

    #[test]
    fn a_page_stays_first_when_another_one_joins_it() {
        let whole = joined(vec![page("A", &["a"]), page("A", &["b"]).first()]);
        assert!(whole.len() == 1 && whole[0].first);
    }

    #[test]
    fn every_id_of_a_page_is_renamed() {
        let form = Field::form(
            "new",
            "Add",
            "plus",
            vec![Input::new("keys", "Keys", Typed::Text)],
            vec![Button::new("new.add", "Add").sends()],
        );
        let toggle = Field::toggle("item.on", "On", true, true);
        let choice = Field::text("item.name", "Name", "", "").when("item.on", &["true"]);
        let mut file = Field::file("item.file", "File", None, &["png"]);
        if let Kind::File { chooser, .. } = &mut file.kind {
            *chooser = Some("item.file.choose".into());
        }
        let group = Group::new("", vec![form, toggle, choice, file]);
        let item = Item {
            buttons: vec![Button::new("item.remove", "Remove")],
            ..Item::new("item", "Item", vec![Tab::new("", vec![group])]).switch("item.on")
        };
        let live = Live {
            switches: vec!["item.on".into()],
            ..Live::default()
        };
        let mut page = Page {
            items: vec![item],
            buttons: vec![Button::new("add", "Add").opens("new")],
            own: Some(Own {
                undo: Some(Button::new("undo", "Undone")),
            }),
            ..Page::new(
                "A",
                vec![Group::new("", vec![Field::windows("look", "", live)])],
            )
        };
        page.rename(&|id| id.insert_str(0, "x/"));
        let text = serde_json::to_string(&page).unwrap();
        for id in [
            "new",
            "new.add",
            "item.on",
            "item.name",
            "item.file",
            "item.file.choose",
            "item.remove",
            "item",
            "look",
            "add",
            "undo",
        ] {
            assert!(text.contains(&format!("\"x/{id}\"")), "{id}: {text}");
            assert!(!text.contains(&format!("\"id\":\"{id}\"")), "{id}: {text}");
        }
        assert!(text.contains("\"id\":\"keys\""));
        page.own = None;
        let whole = Description {
            protocol: PROTOCOL,
            problem: None,
            pages: vec![page],
        };
        assert_eq!(whole.mistakes(), Vec::<String>::new());
        let field = whole.field("x/item.name").unwrap();
        assert_eq!(json!(field.when)["id"], "x/item.on");
    }
}
