import QtQuick
import QtTest
import inkdash

Item {
    id: root
    width: 1872; height: 1404

    Component {
        id: eventsC
        EventList { width: Theme.px(232); height: Theme.px(150); now: new Date(2026, 10, 26, 14, 47) }
    }
    Component {
        id: tightEventsC
        EventList { width: Theme.px(232); height: Theme.px(96); now: new Date(2026, 10, 26, 14, 47) }
    }
    // The dashboard's own size: from the lists' labels (y 214) to the cards' gap (457).
    Component {
        id: emptyC
        EventList { width: Theme.px(234.7); height: Theme.px(457 - 214); now: new Date(2026, 10, 30, 10, 0); events: []; loaded: true }
    }
    Component {
        id: dashC
        Dashboard { now: new Date(2026, 10, 30, 10, 0); art: undefined; artBase: "" }
    }
    Component {
        id: todoC
        TodoList { width: Theme.px(232); height: Theme.px(200) }
    }
    Component {
        id: tightTodoC
        TodoList { width: Theme.px(232); height: Theme.px(100) }
    }

    TestCase {
        name: "EventList"
        when: windowShown

        function test_rows() {
            const list = createTemporaryObject(eventsC, root, {
                events: [{start: "13:30", end: "14:30", title: "b"},
                         {start: "10:00", end: "11:00", title: "a"},
                         {start: "16:00", end: "19:00", title: "c"}]
            })
            compare(list.rows.map(r => r.title), ["a", "b", "c"])
            for (let i = 0; i < 3; i++)
                compare(findChild(findChild(list, "row" + i), "title").font.weight, Font.Normal)   // nothing bold
        }

        function test_tightDropsFinishedFirst() {
            const list = createTemporaryObject(tightEventsC, root, {
                events: [{start: "10:00", end: "11:00", title: "a"},
                         {start: "13:30", end: "14:30", title: "b"},
                         {start: "16:00", end: "19:00", title: "c"},
                         {start: "18:00", end: "19:00", title: "d"}]
            })
            compare(list.maxRows, 3)
            compare(list.rows.map(r => r.title), ["b", "c", "d"])
        }

        function test_allDayFirst() {
            const list = createTemporaryObject(eventsC, root, {
                events: [{start: "16:00", end: "19:00", title: "c"},
                         {title: "Thanksgiving", allDay: true},
                         {start: "10:00", end: "11:00", title: "a"}]
            })
            compare(list.rows.map(r => [r.title, r.time]),
                    [["Thanksgiving", ""], ["a", "10:00"], ["c", "4:00"]])
        }

        function test_allDayKeptWhenTight() {
            const list = createTemporaryObject(tightEventsC, root, {
                events: [{title: "T", allDay: true},
                         {start: "10:00", end: "11:00", title: "a"},
                         {start: "11:00", end: "12:00", title: "b"},
                         {start: "16:00", end: "19:00", title: "c"}]
            })
            compare(list.rows.map(r => r.title), ["T", "c"])      // the gap leaves room for two rows
        }

        function test_today_label() {
            const list = createTemporaryObject(eventsC, root, { events: [] })
            compare(findChild(list, "label").text, "Today")
        }

        function test_gap_only_between_the_two_kinds() {
            const both = createTemporaryObject(eventsC, root, { events: [
                {title: "T", allDay: true}, {start: "16:00", end: "17:00", title: "a"}] })
            const y = (l, i) => findChild(l, "row" + i).y
            compare(y(both, 0), both.rowsTop)
            compare(y(both, 1), both.rowsTop + both.pitch + Theme.px(18))
            const timedOnly = createTemporaryObject(eventsC, root, { events: [
                {start: "16:00", end: "17:00", title: "a"}, {start: "18:00", end: "19:00", title: "b"}] })
            compare(y(timedOnly, 0), timedOnly.rowsTop)           // no gap: the normal gap under the label
            compare(y(timedOnly, 1), timedOnly.rowsTop + timedOnly.pitch)
            const allDayOnly = createTemporaryObject(eventsC, root, { events: [
                {title: "T", allDay: true}, {title: "U", allDay: true}] })
            compare(y(allDayOnly, 1), allDayOnly.rowsTop + allDayOnly.pitch)
        }

        function test_gap_costs_a_row_when_tight() {
            const list = createTemporaryObject(tightEventsC, root, { events: [
                {title: "T", allDay: true}, {start: "16:00", end: "17:00", title: "a"},
                {start: "18:00", end: "19:00", title: "b"}] })
            compare(list.maxRows, 3)
            compare(list.rows.map(r => r.title), ["T", "a"])
        }

        function test_allDayTitleStartsAtLeftEdge() {
            const list = createTemporaryObject(eventsC, root, {
                events: [{title: "Thanksgiving", allDay: true},
                         {start: "10:00", end: "11:00", title: "a"}]
            })
            const allDay = findChild(findChild(list, "row0"), "title")
            const timed = findChild(findChild(list, "row1"), "title")
            compare(allDay.x, 0)
            compare(allDay.width, list.width)
            verify(timed.x > 40)           // timed rows keep the time column
        }

        function test_staleCalendar() {
            // Events last known: they stay, with the note at the right of the label's line.
            const list = createTemporaryObject(emptyC, root, { stale: true,
                events: [{start: "10:00", end: "11:00", title: "a"}], tomorrow: [{start: "09:00", end: "10:00", title: "b"}] })
            const note = findChild(list, "stale"), label = findChild(list, "label")
            verify(note.visible)
            compare(note.text, "Calendar not updating")
            compare(note.color, Theme.grey)
            compare(note.y, label.y)
            compare(note.x + note.width, list.width)
            compare(list.rows.length, 1)
            compare(list.tomorrowRows.length, 1)
            // None known: no claim that the day is empty, no quote, no tomorrow.
            list.events = []
            verify(note.visible)
            verify(!findChild(list, "nothing").visible)
            verify(!findChild(list, "quote").visible)
            compare(list.tomorrowRows.length, 0)
            // Back: the note goes and the empty day says so.
            list.stale = false
            verify(!note.visible)
            verify(findChild(list, "nothing").visible)
        }

        function test_emptyDayQuote() {
            // 30 Nov is day 333 of the year: the fourth quote.
            const list = createTemporaryObject(emptyC, root)
            const nothing = findChild(list, "nothing"), quote = findChild(list, "quote"), author = findChild(list, "author")
            verify(nothing.visible)
            compare(nothing.text, "Nothing scheduled")
            compare(nothing.font.pixelSize, Theme.label[0])
            compare(nothing.font.family, Theme.sans)
            compare(nothing.color, Theme.grey)
            verify(quote.visible)
            compare(quote.text, "“Our life is frittered away by detail. Simplify, simplify.”")
            compare(quote.font.family, Theme.serif)
            compare(quote.font.pixelSize, Theme.text[0])
            compare(quote.font.italic, false)
            compare(quote.color, Theme.grey)
            verify(quote.lineCount >= 2)
            verify(author.visible)
            compare(author.text, "— Thoreau")
            compare(author.font.family, Theme.sans)
            compare(author.font.pixelSize, Theme.label[0])
            compare(author.color, Theme.grey)
            // The capitals of "Nothing scheduled" level with TODO's first row.
            const capTop = t => t.y + t.baselineOffset - Theme.sansCap * t.font.pixelSize
            fuzzyCompare(capTop(nothing), list.rowsTop + Theme.capTop(Theme.text[0], Theme.text[1], Theme.sansCap), 1)
            // The quote's capitals 24 px under the baseline of "Nothing scheduled"…
            fuzzyCompare(quote.y + quote.baselineOffset - Theme.serifCap * Theme.text[0]
                         - (nothing.y + nothing.baselineOffset), Theme.px(24), 1)
            // …and the author 6 px under the quote's last line, inside the list.
            fuzzyCompare(list.authorTop, list.quoteTop + quote.lineCount * quote.lineBox + Theme.px(6), 0.01)
            fuzzyCompare(author.y + author.baselineOffset, list.authorTop + Theme.baselineIn(Theme.label[0], Theme.label[1]), 1)
            verify(list.authorTop + Theme.label[1] <= list.height)
            // No rows.
            compare(list.rows.length, 0)
        }

        function test_quoteDroppedWhenItWontFit() {
            // A list too short for the quote and its author: "Nothing scheduled" alone.
            const list = createTemporaryObject(emptyC, root, { height: Theme.px(96) })
            verify(findChild(list, "nothing").visible)
            verify(!findChild(list, "quote").visible)
            verify(!findChild(list, "author").visible)
            list.height = Theme.px(457 - 214)
            verify(findChild(list, "quote").visible)
        }

        function test_quoteChangesOnlyWithTheDate() {
            const list = createTemporaryObject(emptyC, root)
            const quote = findChild(list, "quote"), author = findChild(list, "author")
            let changes = 0
            quote.textChanged.connect(() => changes++)
            author.textChanged.connect(() => changes++)
            list.dayOfYearChanged.connect(() => changes++)
            const before = quote.text
            for (const [h, m] of [[10, 1], [10, 2], [13, 37], [23, 59]])
                list.now = new Date(2026, 10, 30, h, m)
            compare(changes, 0, "minute ticks redraw nothing")
            compare(quote.text, before)
            list.now = new Date(2026, 11, 1, 0, 0)
            verify(changes > 0)
            compare(quote.text, "“Rest is not idleness.”")
            compare(author.text, "— John Lubbock")
            // Each day of a ten-day run has its own.
            const seen = []
            for (let d = 1; d <= 10; d++) {
                list.now = new Date(2026, 11, d, 9, 0)
                verify(seen.indexOf(quote.text) < 0, quote.text)
                seen.push(quote.text)
            }
        }

        function test_noEmptyTextWithoutData() {
            // No calendar yet (offline, first load): just the label.
            const list = createTemporaryObject(emptyC, root, { loaded: false })
            for (const name of ["nothing", "quote", "author"])
                verify(!findChild(list, name).visible, name)
            // A day with events: the rows, no empty text.
            list.loaded = true
            list.events = [{start: "10:00", end: "11:00", title: "a"}]
            for (const name of ["nothing", "quote", "author"])
                verify(!findChild(list, name).visible, name)
            compare(list.rows.length, 1)
        }

        function test_dashboardEmptyDay() {
            const events = d => findChild(createTemporaryObject(dashC, root, { d: d }), "events")
            const none = events({ summary: "" })
            verify(!findChild(none, "nothing").visible, "no calendar: no empty text")
            verify(!findChild(none, "quote").visible)
            const empty = events({ summary: "", calendar: { today: [], days: [] } })
            verify(findChild(empty, "nothing").visible, "an empty day")
            verify(findChild(empty, "quote").visible, "room for the quote on the dashboard")
            compare(findChild(empty, "author").text, "— Thoreau")
            const busy = events({ summary: "", calendar: { today: [{start: "10:00", end: "11:00", title: "a"}] } })
            verify(!findChild(busy, "nothing").visible)
        }

        // ---- tomorrow, under today
        function dashList(props) {
            return createTemporaryObject(emptyC, root, props)
        }
        function test_tomorrowUnderToday() {
            const list = dashList({ events: [{start: "10:00", end: "11:00", title: "a"}],
                                    tomorrow: [{start: "09:00", end: "10:00", title: "y"},
                                               {title: "x", allDay: true}] })
            const label = findChild(list, "tomorrowLabel")
            verify(label.visible)
            compare(label.text, "Tomorrow")
            compare(list.tomorrowRows.map(r => r.title), ["x", "y"])   // all-day first
            // The label 24 px under today's last row; its rows sit under it as today's do under TODAY.
            fuzzyCompare(list.tomorrowTop, list.rowY(0, false) + Theme.text[1] + Theme.px(24), 0.01)
            fuzzyCompare(list.tomorrowRows[0].y, list.tomorrowTop + list.rowsTop, 0.01)
            fuzzyCompare(list.tomorrowRows[1].y, list.tomorrowTop + list.rowsTop + list.pitch + list.groupGap, 0.01)
            compare(findChild(list, "tomorrow1").y, list.tomorrowRows[1].y)
            verify(findChild(list, "tomorrow1").y + Theme.text[1] <= list.height + Theme.px(4))
            // Same format: the time in grey, the title after the shared time column.
            const row = findChild(list, "tomorrow1")
            compare(findChild(row, "title").x, list.timeWidth + Theme.px(10))
        }
        function test_tomorrowOnlyInTheRowsLeft() {
            const many = []
            for (let i = 0; i < 12; i++)
                many.push({start: (8 + i) + ":00", end: (8 + i) + ":30", title: "t" + i})
            const list = dashList({ events: [{start: "10:00", end: "11:00", title: "a"},
                                             {start: "12:00", end: "13:00", title: "b"}],
                                    tomorrow: many })
            const n = list.tomorrowRows.length
            verify(n >= 1 && n < 12, "as many as fit: " + n)
            compare(list.tomorrowRows.map(r => r.title), many.slice(0, n).map(e => e.title))   // the earliest
            const last = list.tomorrowRows[n - 1]
            verify(last.y + Theme.text[1] <= list.height + Theme.px(4))
            verify(last.y + list.pitch + Theme.text[1] > list.height + Theme.px(4), "no room for one more")
        }
        function test_noTomorrowWhenTodayIsFull() {
            const today = []
            for (let i = 0; i < 9; i++)
                today.push({start: (15 + i % 8) + ":00", end: "23:30", title: "t" + i})
            const list = dashList({ events: today, tomorrow: [{start: "09:00", end: "10:00", title: "y"}] })
            verify(list.rows.length < 9)
            compare(list.tomorrowRows.length, 0)
            verify(!findChild(list, "tomorrowLabel").visible)
            // Room for today's rows but not the label and one more row: none either.
            const full = dashList({ events: today.slice(0, 7), tomorrow: [{start: "09:00", end: "10:00", title: "y"}] })
            compare(full.rows.length, 7)
            compare(full.tomorrowRows.length, 0)
        }
        function test_tomorrowReplacesTheQuote() {
            const list = dashList({ tomorrow: [{start: "09:00", end: "10:00", title: "y"}] })
            verify(findChild(list, "nothing").visible)
            verify(!findChild(list, "quote").visible)
            verify(!findChild(list, "author").visible)
            compare(list.tomorrowRows.length, 1)
            fuzzyCompare(list.tomorrowTop, findChild(list, "nothing").boxTop + Theme.label[1] + Theme.px(24), 0.01)
            // Nothing tomorrow either: the quote, no Tomorrow label.
            list.tomorrow = []
            verify(findChild(list, "quote").visible)
            verify(!findChild(list, "tomorrowLabel").visible)
        }
        function test_tomorrowNeedsData() {
            const list = dashList({ loaded: false, tomorrow: [{start: "09:00", end: "10:00", title: "y"}] })
            compare(list.tomorrowRows.length, 0)
        }
        function test_tomorrowIgnoresTheClock() {
            const list = dashList({ events: [{start: "10:00", end: "11:00", title: "a"}],
                                    tomorrow: [{start: "09:00", end: "10:00", title: "y"}] })
            let changes = 0
            list.tomorrowRowsChanged.connect(() => changes++)
            for (const [h, m] of [[10, 30], [11, 1], [23, 59]])
                list.now = new Date(2026, 10, 30, h, m)
            compare(changes, 0)
        }
        function test_dashboardPassesTomorrow() {
            const dash = createTemporaryObject(dashC, root, { d: { summary: "", calendar: {
                today: [{start: "10:00", end: "11:00", title: "a"}],
                days: [{date: "2026-11-30", events: [{start: "10:00", end: "11:00", title: "a"}]},
                       {date: "2026-12-01", events: [{start: "09:00", end: "10:00", title: "y"}]}] } } })
            const list = findChild(dash, "events")
            compare(list.tomorrowRows.map(r => r.title), ["y"])
        }

        function test_timeColumnFitsWidestTime() {
            const short = createTemporaryObject(eventsC, root, {
                events: [{start: "12:00", end: "13:00", title: "Lunch"}]
            })
            const long = createTemporaryObject(eventsC, root, {
                events: [{start: "16:00", end: "17:00", title: "a"}, {start: "10:00", end: "11:00", title: "b"}]
            })
            const x = l => findChild(findChild(l, "row0"), "title").x
            verify(x(short) < Theme.px(44.8) + Theme.px(10))
            compare(x(short), short.timeWidth + Theme.px(10))
            verify(short.timeWidth > Theme.px(30))
            verify(long.timeWidth >= short.timeWidth - 1)
        }
    }

    TestCase {
        name: "TodoList"
        when: windowShown

        function test_openTasksOnly() {
            const list = createTemporaryObject(todoC, root, {
                tasks: [{id: "1", title: "x", done: false}, {id: "2", title: "y", done: true}]
            })
            compare(list.rows.map(r => r.title), ["x"])
        }

        function test_overdueShowsItsDueDate() {
            const list = createTemporaryObject(todoC, root, {
                tasks: [{id: "1", title: "Late", done: false, due: "2026-11-12", overdue: true},
                        {id: "2", title: "Today", done: false, due: "2026-11-26", overdue: false},
                        {id: "3", title: "Whenever", done: false, due: null, overdue: false}]
            })
            const due = i => findChild(findChild(list, "row" + i), "due")
            compare(due(0).text, "12 Nov")
            verify(due(0).visible)
            verify(!due(1).visible)
            verify(!due(2).visible)
            const title = findChild(findChild(list, "row0"), "title")
            verify(title.x + title.width <= due(0).x)       // the title stops short of the date
        }

        function test_moreRowWhenTight() {
            const tasks = []
            for (let i = 0; i < 6; i++)
                tasks.push({id: String(i), title: "t" + i, done: false})
            const list = createTemporaryObject(tightTodoC, root, { tasks: tasks })
            compare(list.maxRows, 3)
            compare(list.rows.map(r => r.title), ["t0", "t1", "+4 more"])
            list.tasks = tasks.slice(0, 3)
            compare(list.rows.map(r => r.title), ["t0", "t1", "t2"])
        }

        function test_tickedTaskLingersThenDrops() {
            const list = createTemporaryObject(todoC, root, {
                tasks: [{id: "1", title: "x", done: false}, {id: "2", title: "y", done: false}]
            })
            list.toggle("1")
            compare(!!list.ticked["1"], true)
            compare(list.rows.length, 2)
            tryVerify(() => list.rows.length === 1, 5000)
            compare(list.rows.map(r => r.title), ["y"])
        }

        function test_keeps_tick_on_same_tasks() {
            const list = createTemporaryObject(todoC, root, {
                tasks: [{id: "1", title: "x", done: false}, {id: "2", title: "y", done: false}]
            })
            list.toggle("1")
            list.tasks = [{id: "1", title: "x", done: false}, {id: "2", title: "y", done: false}]
            compare(!!list.ticked["1"], true)
            list.tasks = [{id: "2", title: "y", done: false}]
            compare(!!list.ticked["1"], false)
        }
    }
}
