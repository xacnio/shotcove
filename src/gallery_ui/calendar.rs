//! Date and date range picker.

use super::{icon, model, text, BACKGROUND, BORDER, MUTED, SURFACE};
use crate::ui::{accent, tint};
use crate::{ui::px, Gallery};
use chrono::{Datelike, NaiveDate};
use gpui::{prelude::*, *};
use std::collections::BTreeSet;

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Days,
    Months,
    Years,
}

pub(super) struct Calendar {
    year: i32,
    /// Zero-based.
    month: u32,
    page: Page,
    hovered: Option<NaiveDate>,
}

/// New range after a click, and whether it is complete.
fn pick(
    range: bool,
    start: Option<NaiveDate>,
    end: Option<NaiveDate>,
    day: NaiveDate,
) -> (Option<NaiveDate>, Option<NaiveDate>, bool) {
    if !range {
        return (Some(day), Some(day), true);
    }
    match (start, end) {
        (Some(start), None) if day >= start => (Some(start), Some(day), true),
        _ => (Some(day), None, false),
    }
}

/// Leading blanks (Monday first) and day count.
fn month_shape(year: i32, month: u32) -> (u32, u32) {
    let Some(first) = NaiveDate::from_ymd_opt(year, month + 1, 1) else {
        return (0, 30);
    };
    let days = first
        .checked_add_months(chrono::Months::new(1))
        .map_or(31, |next| (next - first).num_days() as u32);
    (first.weekday().num_days_from_monday(), days)
}

fn arrow(id: &'static str, glyph: &str) -> Stateful<Div> {
    div()
        .id(id)
        .p_1()
        .rounded_sm()
        .cursor_pointer()
        .hover(|style| style.bg(rgb(SURFACE)))
        .child(icon(glyph, MUTED, 14.))
}

fn header(title: String) -> Stateful<Div> {
    div()
        .id("calendar-title")
        .cursor_pointer()
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(0xe3e3e3))
        .child(title)
}

fn tile(id: (&'static str, usize), label: String, selected: bool, marked: bool) -> Stateful<Div> {
    div()
        .id(id)
        .relative()
        // Three tiles and two gaps must fit 230 px.
        .w(px(71.))
        .py_3()
        .flex()
        .justify_center()
        .rounded_lg()
        .cursor_pointer()
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .map(|tile| {
            if selected {
                tile.bg(rgb(accent().base))
                    .text_color(rgb(BACKGROUND))
                    .font_weight(FontWeight::SEMIBOLD)
            } else if marked {
                tile.text_color(rgb(accent().bright))
                    .font_weight(FontWeight::BOLD)
                    .hover(|style| style.bg(rgb(SURFACE)))
            } else {
                tile.text_color(rgb(MUTED))
                    .hover(|style| style.bg(rgb(SURFACE)))
            }
        })
        .child(label)
        .when(marked, |tile| {
            tile.child(dot(selected).bottom(px(4.)).left(px(33.5)))
        })
}

fn dot(selected: bool) -> Div {
    div()
        .absolute()
        .size(px(4.))
        .rounded_full()
        .bg(if selected {
            rgb(0x0f0f0f)
        } else {
            tint(accent().base, 0x99)
        })
}

impl Gallery {
    pub(super) fn toggle_calendar(&mut self, cx: &mut Context<Self>) {
        self.view.calendar = match self.view.calendar {
            Some(_) => None,
            None => {
                let day = self
                    .view
                    .filters
                    .start
                    .unwrap_or_else(|| chrono::Local::now().date_naive());
                Some(Calendar {
                    year: day.year(),
                    month: day.month0(),
                    page: Page::Days,
                    hovered: None,
                })
            }
        };
        cx.notify();
    }

    fn edit_calendar(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Calendar)) {
        if let Some(calendar) = &mut self.view.calendar {
            change(calendar);
            cx.notify();
        }
    }

    fn pick_day(&mut self, day: NaiveDate, cx: &mut Context<Self>) {
        let filters = &mut self.view.filters;
        let (start, end, done) = pick(
            filters.date == model::DATE_RANGE,
            filters.start,
            filters.end,
            day,
        );
        (filters.start, filters.end) = (start, end);
        if done {
            self.view.calendar = None;
        }
        cx.notify();
    }

    pub(super) fn calendar_popover(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let calendar = self.view.calendar.as_ref()?;
        let (year, month) = (calendar.year, calendar.month);
        let dates: BTreeSet<NaiveDate> = self
            .view
            .library
            .items
            .iter()
            .filter_map(|item| item.date.map(|date| date.date_naive()))
            .collect();
        let body =
            match calendar.page {
                Page::Days => self.days(calendar, &dates, cx),
                Page::Months => {
                    let tiles = (0..12u32).map(|index| {
                        let marked = dates
                            .iter()
                            .any(|day| day.year() == year && day.month0() == index);
                        tile(
                            ("calendar-month", index as usize),
                            text::month_short(index).to_owned(),
                            index == month,
                            marked,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.edit_calendar(cx, |calendar| {
                                calendar.month = index;
                                calendar.page = Page::Days;
                            })
                        }))
                    });
                    div()
                        .child(
                            title_row()
                                .child(arrow("calendar-previous", "ChevronLeft").on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.edit_calendar(cx, |calendar| calendar.year -= 1)
                                    }),
                                ))
                                .child(header(year.to_string()).on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.edit_calendar(cx, |calendar| {
                                            calendar.page = Page::Years
                                        })
                                    },
                                )))
                                .child(arrow("calendar-next", "ChevronRight").on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.edit_calendar(cx, |calendar| calendar.year += 1)
                                    }),
                                )),
                        )
                        .child(div().flex().flex_wrap().gap_2().children(tiles))
                }
                Page::Years => {
                    let decade = year.div_euclid(10) * 10;
                    let tiles = (0..12).map(|index| {
                        let value = decade - 1 + index;
                        tile(
                            ("calendar-year", index as usize),
                            value.to_string(),
                            value == year,
                            dates.iter().any(|day| day.year() == value),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.edit_calendar(cx, |calendar| {
                                calendar.year = value;
                                calendar.page = Page::Months;
                            })
                        }))
                    });
                    div()
                        .child(
                            title_row()
                                .child(arrow("calendar-previous", "ChevronLeft").on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.edit_calendar(cx, |calendar| calendar.year -= 12)
                                    }),
                                ))
                                .child(header(format!("{} - {}", decade - 1, decade + 10)))
                                .child(arrow("calendar-next", "ChevronRight").on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.edit_calendar(cx, |calendar| calendar.year += 12)
                                    }),
                                )),
                        )
                        .child(div().flex().flex_wrap().gap_2().children(tiles))
                }
            };
        let button = self.view.date_button.clone();
        let popover = div()
            .debug_selector(|| "calendar".to_owned())
            .occlude()
            .w(px(256.))
            .p_3()
            .rounded(px(18.))
            .border_1()
            .border_color(rgba(super::glass::EDGE))
            .bg(rgba(super::glass::SHEET))
            .shadow_lg()
            .font_family("Manrope")
            .line_height(relative(1.5))
            .on_mouse_down_out(cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                // The opener toggles itself.
                if !button.get().contains(&event.position) {
                    this.view.calendar = None;
                    cx.notify();
                }
            }))
            .child(body);
        let corner = self.view.date_button.get().bottom_right() + point(px(0.), px(6.));
        Some(
            deferred(
                anchored()
                    .anchor(Corner::TopRight)
                    .position(corner)
                    .snap_to_window()
                    .child(popover),
            )
            .into_any_element(),
        )
    }

    fn days(
        &self,
        calendar: &Calendar,
        dates: &BTreeSet<NaiveDate>,
        cx: &mut Context<Self>,
    ) -> Div {
        let (year, month) = (calendar.year, calendar.month);
        let filters = &self.view.filters;
        let range = filters.date == model::DATE_RANGE;
        let (start, end) = (filters.start, filters.end);
        let (blank, days) = month_shape(year, month);
        let cell = || div().flex_1().flex().justify_center();
        let names: [&str; 7] = if crate::i18n::language() == "tr" {
            ["P", "S", "Ç", "P", "C", "C", "P"]
        } else {
            ["M", "T", "W", "T", "F", "S", "S"]
        };
        let numbers = (1..=days).filter_map(|number| {
            let day = NaiveDate::from_ymd_opt(year, month + 1, number)?;
            let marked = dates.contains(&day);
            let first = range && start == Some(day);
            let last = range && end == Some(day);
            let between = range && start.zip(end).is_some_and(|(a, b)| day > a && day < b);
            // Range preview.
            let preview = range && end.is_none() && start.zip(calendar.hovered).is_some();
            let hover_end = preview && start < Some(day) && calendar.hovered == Some(day);
            let hover_between = preview && start < Some(day) && Some(day) < calendar.hovered;
            let chosen = (!range && start == Some(day)) || first || last || hover_end;
            let button = div()
                .id(("calendar-day", number as usize))
                .debug_selector(move || format!("calendar-day-{number}"))
                .relative()
                .size(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_lg()
                .cursor_pointer()
                .text_size(px(11.))
                .font_weight(FontWeight::MEDIUM)
                .map(|button| {
                    if chosen {
                        button
                            .bg(rgb(accent().base))
                            .text_color(rgb(BACKGROUND))
                            .font_weight(FontWeight::SEMIBOLD)
                    } else if between {
                        button
                            .rounded_none()
                            .bg(tint(accent().base, 0x1a))
                            .text_color(rgb(accent().soft))
                    } else if hover_between {
                        button
                            .rounded_none()
                            .bg(rgba(0x22222280))
                            .text_color(rgb(0xc8c8c8))
                    } else if marked {
                        button
                            .text_color(rgb(accent().bright))
                            .font_weight(FontWeight::BOLD)
                            .hover(|style| style.bg(rgb(SURFACE)))
                    } else {
                        button
                            .text_color(rgb(MUTED))
                            .hover(|style| style.bg(rgb(SURFACE)))
                    }
                })
                .child(number.to_string())
                .when(marked, |button| {
                    button.child(dot(chosen).bottom(px(2.)).left(px(12.)))
                })
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    if *hovered {
                        this.edit_calendar(cx, |calendar| calendar.hovered = Some(day));
                    }
                }))
                .on_click(cx.listener(move |this, _, _, cx| this.pick_day(day, cx)));
            Some(
                cell()
                    .when((first && end.is_some()) || last || between, |cell| {
                        cell.bg(tint(accent().base, 0x1a))
                            .when(first, |cell| cell.rounded_l_lg())
                            .when(last, |cell| cell.rounded_r_lg())
                    })
                    .child(button),
            )
        });
        let mut cells = (0..blank)
            .map(|_| cell().h(px(28.)))
            .chain(numbers)
            .collect::<Vec<_>>();
        cells.resize_with(cells.len().next_multiple_of(7), || cell().h(px(28.)));
        let mut cells = cells.into_iter();
        let weeks = std::iter::from_fn(|| {
            let week = cells.by_ref().take(7).collect::<Vec<_>>();
            (!week.is_empty()).then(|| div().flex().children(week))
        })
        .collect::<Vec<_>>();
        div()
            .child(
                title_row()
                    .mb_2()
                    .pb_0()
                    .border_b_0()
                    .child(
                        arrow("calendar-previous", "ChevronLeft").on_click(cx.listener(
                            |this, _, _, cx| {
                                this.edit_calendar(cx, |calendar| {
                                    if calendar.month == 0 {
                                        calendar.year -= 1;
                                    }
                                    calendar.month = (calendar.month + 11) % 12;
                                })
                            },
                        )),
                    )
                    .child(
                        header(text::upper(&format!("{} {year}", text::month_long(month))))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.edit_calendar(cx, |calendar| calendar.page = Page::Months)
                            })),
                    )
                    .child(arrow("calendar-next", "ChevronRight").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.edit_calendar(cx, |calendar| {
                                if calendar.month == 11 {
                                    calendar.year += 1;
                                }
                                calendar.month = (calendar.month + 1) % 12;
                            })
                        },
                    ))),
            )
            .child(
                div()
                    .flex()
                    .mb(px(6.))
                    .text_size(px(9.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(0x666666))
                    .children(names.map(|name| cell().child(name))),
            )
            // Explicit weeks: sevenths of the width round up and wrap early.
            .child(div().flex().flex_col().gap(px(2.)).children(weeks))
    }
}

fn title_row() -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .mb_3()
        .pb_2()
        .border_b_1()
        .border_color(rgb(BORDER))
}

#[cfg(test)]
mod tests {
    use super::{month_shape, pick};
    use chrono::NaiveDate;

    #[test]
    fn ranges_are_picked_in_two_clicks_and_months_start_on_monday() {
        let day = |day| NaiveDate::from_ymd_opt(2026, 6, day).unwrap();
        assert_eq!(
            pick(false, None, None, day(3)),
            (Some(day(3)), Some(day(3)), true)
        );
        assert_eq!(pick(true, None, None, day(3)), (Some(day(3)), None, false));
        assert_eq!(
            pick(true, Some(day(3)), None, day(9)),
            (Some(day(3)), Some(day(9)), true)
        );
        assert_eq!(
            pick(true, Some(day(3)), None, day(1)),
            (Some(day(1)), None, false)
        );
        assert_eq!(
            pick(true, Some(day(3)), Some(day(9)), day(12)),
            (Some(day(12)), None, false)
        );
        // June 2026 starts on a Monday, February 2026 on a Sunday.
        assert_eq!(month_shape(2026, 5), (0, 30));
        assert_eq!(month_shape(2026, 1), (6, 28));
        assert_eq!(month_shape(2024, 1), (3, 29));
    }
}
