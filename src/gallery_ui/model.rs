//! Filtering, sorting and grouping.

use super::text;
use crate::{i18n::t, library::Item, tag::Tag};
use chrono::{DateTime, Datelike, Days, Local, NaiveDate};
use std::{cmp::Ordering, sync::Arc};

pub const SOURCE_LOCAL: u8 = 1;
pub const SOURCE_DRIVE: u8 = 2;
pub const SOURCE_FAVORITE: u8 = 3;

pub const SORT_KEYS: [&str; 6] = [
    "dateDesc", "dateAsc", "nameAsc", "nameDesc", "sizeDesc", "sizeAsc",
];
pub const GROUP_KEYS: [&str; 7] = ["none", "day", "month", "year", "app", "source", "tag"];
pub const DATE_KEYS: [&str; 10] = [
    "dateAll",
    "dateToday",
    "dateYesterday",
    "date7",
    "date30",
    "dateThisWeek",
    "dateThisMonth",
    "dateThisYear",
    "dateCustomDate",
    "dateCustomRange",
];
pub const GROUP_NONE: usize = 0;
pub const GROUP_DAY: usize = 1;
pub const GROUP_YEAR: usize = 3;
pub const DATE_CUSTOM: usize = 8;
pub const DATE_RANGE: usize = 9;

#[derive(Clone, Hash, PartialEq)]
pub struct Filters {
    pub source: u8,
    /// Empty string: no application.
    pub app: Option<String>,
    /// Empty string: untagged.
    pub tag: Option<String>,
    pub date: usize,
    pub start: Option<NaiveDate>,
    pub end: Option<NaiveDate>,
    pub query: String,
    pub sort: usize,
    pub group: usize,
}

impl Default for Filters {
    fn default() -> Self {
        Self {
            source: 0,
            app: None,
            tag: None,
            date: 0,
            start: None,
            end: None,
            query: String::new(),
            sort: 0,
            group: GROUP_DAY,
        }
    }
}

pub struct Group {
    pub label: Option<String>,
    /// Indices into [`Model::items`].
    pub members: Vec<usize>,
}

#[derive(Default)]
pub struct Model {
    /// What the filters show, in sort order.
    pub items: Arc<Vec<Item>>,
    pub groups: Vec<Group>,
}

fn date_matches(filters: &Filters, date: Option<DateTime<Local>>, now: DateTime<Local>) -> bool {
    if filters.date == 0 {
        return true;
    }
    let Some(at) = date else {
        return false;
    };
    let day = at.date_naive();
    let today = now.date_naive();
    match filters.date {
        1 => day >= today,
        2 => today.checked_sub_days(Days::new(1)) == Some(day),
        3 => at >= now - chrono::Duration::days(7),
        4 => at >= now - chrono::Duration::days(30),
        // Monday first.
        5 => today
            .checked_sub_days(Days::new(today.weekday().num_days_from_monday().into()))
            .is_some_and(|monday| day >= monday),
        6 => (day.year(), day.month()) >= (today.year(), today.month()),
        7 => day.year() >= today.year(),
        DATE_CUSTOM => filters.start.is_none_or(|start| day == start),
        _ => {
            filters.start.is_none_or(|start| day >= start)
                && filters.end.is_none_or(|end| day <= end)
        }
    }
}

fn matches(filters: &Filters, item: &Item, now: DateTime<Local>) -> bool {
    if filters.source == SOURCE_LOCAL && item.path.is_none() {
        return false;
    }
    if filters.source == SOURCE_DRIVE && item.drive_id.is_none() {
        return false;
    }
    if filters.source == SOURCE_FAVORITE && !item.is_favorite() {
        return false;
    }
    if let Some(app) = &filters.app {
        if item.app.as_deref().unwrap_or_default() != app {
            return false;
        }
    }
    if !date_matches(filters, item.date, now) {
        return false;
    }
    if let Some(tag) = &filters.tag {
        let tagged = if tag.is_empty() {
            item.tags.iter().all(|id| id == crate::library::FAVORITE)
        } else {
            item.tags.contains(tag)
        };
        if !tagged {
            return false;
        }
    }
    let query = filters.query.trim().to_lowercase();
    query.is_empty()
        || format!(
            "{} {}",
            item.name,
            item.title.as_deref().unwrap_or_default()
        )
        .to_lowercase()
        .contains(&query)
}

pub fn compare_names(a: &str, b: &str) -> Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| a.cmp(b))
}

fn compare(sort: usize, a: &Item, b: &Item) -> Ordering {
    let name = || compare_names(&a.name, &b.name);
    match sort {
        1 => a.date.cmp(&b.date).then_with(name),
        2 => name(),
        3 => compare_names(&b.name, &a.name),
        4 => b.size.cmp(&a.size).then_with(name),
        5 => a.size.cmp(&b.size).then_with(name),
        _ => b.date.cmp(&a.date).then_with(name),
    }
}

/// One heading per tag.
fn headings(group: usize, item: &Item, tags: &[Tag]) -> Vec<String> {
    let label = |key: &str| t(&format!("gallery.groupLabels.{key}")).to_string();
    let dated = |format: fn(NaiveDate) -> String| {
        vec![item
            .date
            .map_or_else(|| label("unknown"), |date| format(date.date_naive()))]
    };
    match group {
        1 => dated(text::day),
        2 => dated(text::month_year),
        3 => dated(|date| date.year().to_string()),
        4 => vec![item.app.clone().unwrap_or_else(|| label("general"))],
        5 => vec![label(match (&item.path, &item.drive_id) {
            (Some(_), Some(_)) => "synced",
            (_, Some(_)) => "driveOnly",
            _ => "localOnly",
        })],
        _ => {
            let names: Vec<String> = item
                .tags
                .iter()
                .filter_map(|id| tags.iter().find(|tag| &tag.id == id))
                .map(|tag| tag.name.clone())
                .collect();
            if names.is_empty() {
                vec![label("untagged")]
            } else {
                names
            }
        }
    }
}

pub fn build(all: &[Item], tags: &[Tag], filters: &Filters, now: DateTime<Local>) -> Model {
    let mut items: Vec<Item> = all
        .iter()
        .filter(|item| matches(filters, item, now))
        .cloned()
        .collect();
    items.sort_by(|a, b| compare(filters.sort, a, b));
    let mut groups: Vec<Group> = Vec::new();
    if filters.group == GROUP_NONE {
        groups.push(Group {
            label: None,
            members: (0..items.len()).collect(),
        });
    } else {
        let mut at = std::collections::HashMap::new();
        for (index, item) in items.iter().enumerate() {
            for heading in headings(filters.group, item, tags) {
                let slot = *at.entry(heading.clone()).or_insert_with(|| {
                    groups.push(Group {
                        label: Some(heading),
                        members: Vec::new(),
                    });
                    groups.len() - 1
                });
                if groups[slot].members.last() != Some(&index) {
                    groups[slot].members.push(index);
                }
            }
        }
    }
    Model {
        items: Arc::new(items),
        groups,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(month: u32, day: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, month, day, 12, 0, 0).unwrap()
    }

    fn item(name: &str, date: DateTime<Local>, size: u64) -> Item {
        Item {
            name: name.into(),
            path: Some(name.into()),
            drive_id: None,
            drive_link: None,
            title: None,
            app: None,
            date: Some(date),
            size,
            tags: Vec::new(),
            modified: None,
        }
    }

    fn names(model: &Model) -> Vec<&str> {
        model.items.iter().map(|item| item.name.as_str()).collect()
    }

    #[test]
    fn favourites_are_filtered_and_do_not_count_as_a_tag() {
        let mut starred = item("a.png", at(6, 11), 1);
        starred.tags = vec![crate::library::FAVORITE.into()];
        let all = [starred, item("b.png", at(6, 10), 1)];
        let mut filters = Filters {
            source: SOURCE_FAVORITE,
            ..Filters::default()
        };
        assert_eq!(names(&build(&all, &[], &filters, at(6, 11))), ["a.png"]);
        filters.source = 0;
        filters.tag = Some(String::new());
        assert_eq!(
            names(&build(&all, &[], &filters, at(6, 11))),
            ["a.png", "b.png"]
        );
    }

    #[test]
    fn filters_sorts_and_groups() {
        let mut tagged = item("b.png", at(6, 10), 5);
        tagged.tags = vec!["1".into(), "2".into()];
        tagged.app = Some("Code".into());
        let all = [
            item("a.png", at(6, 11), 1),
            tagged,
            item("c.png", at(5, 1), 9),
        ];
        let tags = ["1", "2"].map(|id| Tag {
            id: id.into(),
            name: format!("tag {id}"),
            color: "#ef4444".into(),
        });
        // A Thursday.
        let now = at(6, 11);
        let mut filters = Filters::default();
        let model = build(&all, &tags, &filters, now);
        assert_eq!(names(&model), ["a.png", "b.png", "c.png"]);
        assert_eq!(model.groups[0].label.as_deref(), Some("June 11, 2026"));

        filters.group = 6;
        let model = build(&all, &tags, &filters, now);
        let labels: Vec<_> = model
            .groups
            .iter()
            .map(|group| (group.label.as_deref().unwrap(), group.members.len()))
            .collect();
        assert_eq!(labels, [("Untagged", 2), ("tag 1", 1), ("tag 2", 1)]);

        filters.sort = 4;
        filters.date = 5;
        assert_eq!(
            names(&build(&all, &tags, &filters, now)),
            ["b.png", "a.png"]
        );
        filters.date = 2;
        assert_eq!(names(&build(&all, &tags, &filters, now)), ["b.png"]);
        filters.date = DATE_RANGE;
        filters.end = NaiveDate::from_ymd_opt(2026, 5, 31);
        assert_eq!(names(&build(&all, &tags, &filters, now)), ["c.png"]);

        // "General": no application.
        let filters = Filters {
            app: Some(String::new()),
            ..Filters::default()
        };
        assert_eq!(
            names(&build(&all, &tags, &filters, now)),
            ["a.png", "c.png"]
        );
    }
}
