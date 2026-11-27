# E-ink home dashboard — design spec (board 30)

Reference render: `dashboard.html` (static, 800×480, open in a browser). Sample data only.
Where this spec and the render disagree, the spec wins. Three later changes aren't in the render:

- the artwork title is 16 px;
- the Heat card shows humidity;
- the Home card shows only exceptions, top-aligned under its label, with no all-clear line.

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
| Sans label | Zen Kaku Gothic Antique | 500, UPPERCASE, +0.1em | 14 / 1.3 | Section labels (TODAY, HEAT…) |
| Sans text | Zen Kaku Gothic Antique | 400 (700 for emphasis) | 16 / 1.3 | Everything else |

Rule: serif for what you *read* (masthead, summary, art title); sans for what you *scan or tap*.
Fonts: Google Fonts (`Shippori+Mincho+B1:wght@500;700;800`, `Zen+Kaku+Gothic+Antique:wght@400;500;700`). Bundle them for an offline device.

## Layout
- Padding 28 px all round; gutter 24 px everywhere.
- Rows: top 2fr / bottom 1fr (≈267 / 133 px), 24 px gap.
- Top row: 3 equal columns.
  - Columns 1–2 (one block): `[time + day/date + weather]` | `[Today list]`, then the summary as one full-width line beneath.
  - Column 3: artwork (fills height) + caption (title 16 serif, credit 16 sans grey).
- Bottom row: 4 equal columns, bottom-aligned: Heat · Lights · Car · Home.

## Components
- **Weather:** icon (30 px) + current temp (H2) over `H°/ L°` (grey); 3-day list `Day  icon  H°/ L°`.
- **Today:** all-day events first, starting at the left edge (no time column); then timed events (time in grey, 2.8em column; next big event bold); then open to-dos with checkboxes in the time column. Completed to-dos hidden.
- **Action card:** label → 44 px control row → one grey text line.
  - Visible buttons are 36 px circles (1.5 px outline, or solid black when on); hit area 44×44 (~8.8 mm). Edge buttons bleed 4 px outside the card so circles align with the label.
  - Heat: − / setpoint (H2) / +; line "Heating · RH 38%" (action, indoor humidity; the humidity is left out when unknown). The current temperature isn't shown: with it, the line would be 191 px on the 168 px card. Section labels are titles only.
  - Lights: three bulb circles, name under each; solid = on.
  - Car: charge % (H2) + 4 px bar; line "To 80% · 11:40 pm". The tick at the charge limit, and the "To 80%", show only while charging: the AC limit on AC, the DC limit on DC fast charging.
- **Home (exceptions only):** active items bold black with icon (e.g. "Garage open since 3:10", printer ETA, power draw).
  - When everything is normal the card shows only its label: no "all clear" line. A closed garage shows nothing.
  - The label sits at the top like the other cards'. Rows hang from just under it, so a full card's third row lines up with the other cards' grey lines.
  - At most three rows; past that, the third becomes "+N more".

## Behaviour notes
- Summary is LLM-written, ≤ 2 lines at 488 px (~100 chars); mention only what's unusual.
- Artwork rotates daily; the art column can later host timers / media controls.
- Top block has ~3 px of vertical slack: a 3rd summary line will overflow.