# E-ink home dashboard — design spec (board 30)

Reference render: `dashboard.html` (static, 800×480, open in a browser). Sample data only.
Where this spec and the render disagree, the spec wins. Later changes aren't in the render:

- 16 px padding and 32 px gutters (the render uses 28 and 24);
- the top row: events under the date, weather and TODO in column 2 (the render has the weather under the date and one Today list);
- the artwork title is 16 px;
- the Heat card's line reads "Idle · RH 48%";
- the Home card shows only exceptions, top-aligned under its label, with no all-clear line;
- all-day events start at the left edge;
- the car's limit tick shows only while charging;
- the car card's label reads EV.

## Display
- 7.3" landscape e-ink, 800×480 px, touch. ≈128 ppi → 1 px ≈ 0.2 mm.
- Colour: black `#000`, white `#fff`, greys `#555` (secondary text), `#ccc` (bar track), `#ececec` (art ground). No other values.
- Strokes ≥ 1.5 px; avoid thin/light weights (e-ink breaks up hairlines).

## Type — two families, five sizes
| Role | Family | Weight | Size / line-height | Used for |
|---|---|---|---|---|
| Serif H1 | Shippori Mincho B1 | 800 | 80 / 0.78 | Time |
| Serif H2 | Shippori Mincho B1 | 700 | 28 / 1.1 | Day name, current temp, setpoint, charge % |
| Serif paragraph | Shippori Mincho B1 | 500 | 18 / 1.4 | Daily summary |
| Serif small | Shippori Mincho B1 | 500 | 16 / 1.3 | Artwork title (same size as its sans credit) |
| Sans label | Zen Kaku Gothic Antique | 500, UPPERCASE, +0.1em | 14 / 1.3 | Section labels (TODO, HEAT…) |
| Sans text | Zen Kaku Gothic Antique | 400 (700 for emphasis) | 16 / 1.3 | Everything else |

Rule: serif for what you *read* (masthead, summary, art title); sans for what you *scan or tap*.
Fonts: Google Fonts (`Shippori+Mincho+B1:wght@500;700;800`, `Zen+Kaku+Gothic+Antique:wght@400;500;700`). Bundle them for an offline device.

## Layout
- Padding 16 px all round; gutter 32 px everywhere: between the columns, between the bottom cards, and between the top block and the cards.
- Rows: the cards (95 px tall) sit on the bottom padding; the top block fills the height above them, less one gutter (y 16–337).
- Top row: 3 equal columns.
  - Column 1: time, day/date, then today's events (no label: they're implicitly today's).
  - Column 2: weather at the top, then TODO. The first task row and the first event row share a y, so the two lists line up row for row.
  - Under columns 1–2: the summary, one line across both.
  - Column 3: artwork (fills height) + caption (title 16 serif, credit 16 sans grey).
- Bottom row: 4 equal columns, bottom-aligned: Heat · Lights · EV · Home.

## Components
- **Weather:** icon (30 px) + current temp (H2) over `H°/ L°` (grey); 3-day list `Day  icon  H°/ L°`.
- **Events:** all-day events first, starting at the left edge (no time column); then timed events (time in grey, in a column as wide as the widest time listed, then a 10 px gap). No event is bold: marking the next one would cost a partial refresh each time an event starts. When rows run out, events that are over go first.
- **TODO:** open tasks, a 14 px checkbox then the title. An overdue task shows its due date in grey at the right ("25 Nov"). Completed tasks hidden. Past the rows that fit, the last row reads "+N more" in grey.
- **Action card:** label → 44 px control row → one grey text line.
  - Visible buttons are 36 px circles (1.5 px outline, or solid black when on); hit area 44×44 (~8.8 mm). Edge buttons bleed 4 px outside the card so circles align with the label.
  - Heat: − / setpoint (H2) / +; line "Heating · RH 38%" (action, indoor humidity; the humidity is left out when unknown). The current temperature isn't shown: with it, the line would be 191 px on the 168 px card. Section labels are titles only.
  - Lights: three bulb circles, name under each; solid = on.
  - EV (the car; labelled EV): charge % (H2) + 4 px bar; line "To 80% · 11:40 pm". The tick at the charge limit, and the "To 80%", show only while charging: the AC limit on AC, the DC limit on DC fast charging.
- **Home (exceptions only):** active items bold black with icon (e.g. "Garage open since 3:10", printer ETA, power draw).
  - When everything is normal the card shows only its label: no "all clear" line. A closed garage shows nothing.
  - The label sits at the top like the other cards'. Rows hang from just under it, so a full card's third row lines up with the other cards' grey lines.
  - At most three rows; past that, the third becomes "+N more".

## Behaviour notes
- Summary is LLM-written, ≤ 2 lines (~100 chars); mention only what's unusual. The line is 501 px wide; the add-on checks the fit at 488 px, so it errs short.
- Artwork: a random work at boot, then the next one each day; the panel is cut 0.88 wide to 1 tall, the art box's shape. The art column can later host timers / media controls.
- The summary is capped at two lines and sits on the top block's bottom edge; the events and TODO lists stop 18 px above it. With no summary, the lists run down to the top block's bottom edge.