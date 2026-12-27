# Rendering: keeping the panel fast

The panel is slow in two ways. A waveform takes 0.3–0.6 s whatever its size, and a whole screen of pixels takes about 0.4 s to send. [`hardware.md`](hardware.md) has those measurements. The renderer and the driver send few pixels, pick the shortest waveform that will do, and keep both out of the way of a touch.

| Part | Code |
|---|---|
| Greys to levels, `Frame` | `crates/render/src/lib.rs` |
| Slint's window, drawn a line at a time | `crates/render/src/surface.rs` |
| The kept frame, updates and looks | `crates/render/src/pipeline.rs` |
| Presses and the order of commands | `crates/render/src/press.rs` |
| Touch reports to presses, taps and changes | `crates/render/src/runner.rs` |
| A model of the controller, for tests | `crates/render/src/model.rs` |
| The IT8951 driver | `crates/it8951/src/lib.rs` |
| The bus and its clocks | `firmware/src/board.rs` |
| The driver as the renderer's `Controller` | `firmware/src/device.rs` |

## Frames

- Slint draws a line at a time into one byte of grey a pixel (`Grey`, `Surface::walk`). It keeps no screen of its own.
- `Panel::reduce` turns each line into 16 levels, four pixels to a `u16` word. A grey goes through a table (`LEVELS_16`), and a word of four white pixels is written whole.
- `Frame` holds the screen that way: 4 bits a pixel, in the order the controller takes them. The panel is mirrored, so a row's words run right to left, and the pixels in each word too (`Panel::word`).
- `It8951::load` sends an area's words as they are, high byte first. For the mirror it only counts the area's x from the other edge (`It8951::controller_area`).
- Every area is on the controller's 4 px grid (`Rect::aligned`), so a row of any area is whole words. No comparison, copy or load has a part word at either end.
- Two frames are kept, both made at start. `Pipeline::shown` is what the panel shows once every update has been sent. `Pipeline::pressed` holds each control's pressed look at the control's own place, and is grey (level 7) everywhere else, where nothing reads it.
- An `Update` holds only its area and waveform. A load reads that area straight out of a frame, a row at a time (`Controller::load`).

## Redrawing only what changed

A small change goes through `Pipeline::advance`:

1. Slint says which areas are dirty, on the 4 px grid, in a walk that blends nothing (`Surface::changed_areas`).
2. Each area is grown by the bleed on every side, and areas that then overlap are merged, so no pixel is drawn twice.
3. Slint prepares only the items near those areas, and only the areas' lines are blended (`Surface::draw_near`).
4. Each row is reduced and compared with the kept frame, a word at a time (`Changed::row`). Only the words that differ are written; a row that stays is only read.
5. Each area's update is the smallest rectangle that holds its changed pixels, widened to the grid (`Changed::update`). A redraw that moves no pixel sends nothing.

The bleed is there because Slint marks only an element's box dirty, and ink can reach outside it, as an accent on a tall capital does. `ui::INK_BLEED` is 12 px, the most any text style's tallest glyph overhangs its box, and a test holds every style to it. The bleed widens what is drawn and compared, never what is sent.

Step 3 uses a call Slint does not make public, `Surface::mark_near`. It is the only such use.

A page change goes through `Pipeline::redraw`: one walk of the whole scene, compared with the kept frame in the same way.

### A page change streams into the load

Once the changes found so far cover half the screen (`WHOLE_SHARE`) the turn is sure to go as the whole screen, since they only grow. From that row on, and for the rows drawn before it, `Pipeline::redraw_with` tells its caller how many rows of the kept frame are final, and `Controller::stream` puts them into the controller's memory while Slint draws the rest. When the last row is in, the memory holds what a load of the whole frame would, and the update is `Scheduler::update_loaded`: its load is skipped, and its turn comes as any update's does.

- A turn that ends as areas, or as nothing, hands no row over, and loads as before.
- Only a whole turn streams. The controller must be idle and no earlier update may wait between its load and its shows (`Scheduler::open`); otherwise the turn is drawn, and loaded when its turn comes.
- The firmware queues each 4092-byte chunk with the SPI driver and packs the next while it goes (`wire::Wire`, two chunk buffers in internal RAM), polling for the chunk that went at each row of the draw. Everything is on the UI core, and a turn waits only for the last chunk. The queued transfers go through a device of their own with no completion callback, so the driver's interrupt handler runs entirely from IRAM and a flash write cannot meet it with the cache off.
- A look, a press or a small update is a few KB and over in a few ms: each takes the blocking load, which the queue's wake-up would only slow.

`firmware/perf-budget` holds a ticked checkbox to two walks, neither of the whole scene, and its `advance` to a ceiling on the device.

## A waveform for each update

- An update is DU when every changed pixel ends black or white, and GC16 when any ends grey (`Changed::row`). The test is on nibble masks of the words that differ (`ends_grey`), so no row is unpacked.
- Only changed pixels count. A grey that stays beside a black-and-white change does not make it GC16.
- GC16 drives every pixel of its area, so its margins flash ([`hardware.md`](hardware.md#waveforms)). The tight rectangle of step 5 keeps the flash to what changed.
- When a change's updates cover half the screen or more, the whole screen is sent as one GC16 update: one clean flash in place of several (`WHOLE_SHARE`).
- The component names areas to draw black and white (`Runner::new`'s `cuts`), and every frame is drawn through them. A zone that appears, disappears or moves is drawn again, so it changes under DU where it comes and under GC16 where it goes.
- The first page follows an INIT clear and is GC16 (`Device::clear`, `Pipeline::first`).
- An update with `clear_ghost` is shown a second time in GC16 over the same area. `Runner::change_clearing` and `Runner::redraw_clearing` ask for it; the firmware's `clear-ghost` feature turns it on for page changes.

## Presses

A control must look pressed at once, and no draw, load or waveform choice is quick enough. So a touch does none of them.

The controller keeps an image in its own memory. A load changes that memory and not the panel; ink moves only on a display command. Every control's pressed look is therefore loaded ahead from the pressed frame and waits there. A touch costs one display command, 12–14 ms (measured).

**The fast table.** Declaring 45 °C picks a warmer waveform table, on which DU takes about 180 ms in place of 0.30–0.33 s (measured), but under-drives the ink at room temperature. Presses use it (`Controller::fast_table`). It is left on between presses, so a touch does not pay for the switch, about 20 ms (measured).

**A look.** `Look` is a control's area. Its pixels are in the pressed frame, at the control's place. `Pipeline::looks` lays one down whole: the control's clip box (its drawn box on the grid) is copied from the kept frame, then Slint's rows for the pressed state are drawn over it, through the cut zone (`Zones::cut`) so that every pixel of the drawn box is black or white, text included, and DU can show it. The area is what Slint redrew within the clip box; the kept pixels around the control's ink are the same in both frames.

Controls never overlap: a test holds the drawn boxes of every page apart. `Scheduler::set_controls` applies the rule to the drawn boxes on the grid, in two passes: the controls that stay first, then the new ones in order. A new control that overlaps one already placed is not asked for a look, so a touch on it shows no press; the log says so once for the page. Stale looks do not count, but a new control waits to load its look until an overlapping stale control still pressed on the panel has been released.

| When | Sent to the controller | Table |
|---|---|---|
| Before a touch | load the area from the pressed frame | fast |
| Touch | display, DU | fast |
| Once the pressed ink has run | switch table, load the area from the kept frame | real |
| Lift | display, DU (GC16 if a GC16 update went over the held control) | real |
| After the release | load the area from the pressed frame, switch table | fast |

**The release rule.** A page's first draw is antialiased, in GC16, and a press shows its black-and-white look in DU. From a control's first press until the next whole-screen draw, the control's box is black and white. A whole-screen draw is a page turn or an `advance` that sends the whole screen; a partial `redraw` ends it too, as it draws every pixel, but a GC16 update over the box does not, and neither does the scheduler's overflow GC16:

- When the press's ink starts, the box (the drawn box inside the look's area) is thresholded in the kept frame, and listed in the pipeline (`Pipeline::black_and_white`, called by `Runner::step` from `Scheduler::take_inked`). Every later draw through the box is thresholded as it is compared (`black_and_white_row`), so the release, a checkbox tick or a counter inside the box ends black or white and goes out as DU on the real table.
- The kept frame always equals what the panel shows, so the box is listed only once the press is inked. A press forgotten before its ink, because an update went over its control first, lists nothing.
- A GC16 update over a held control makes its release GC16, and the queued updates that meet it.
- A `redraw`, and an `advance` that sends the whole screen, draw every box antialiased again and empty the list; the second draws only the listed boxes again, not the page. A box whose control has gone or moved, and is not pressed on the panel, is dropped at the next change and drawn again too (`Pipeline::drop_boxes`). The list holds 64 boxes; a press that would be the 65th is not listed and its release is GC16.
- A press under-drives on the fast table, and a DU release does not drive a pixel that keeps the level the press gave it. Those pixels stay slightly light until a GC16 of their area. This is accepted; the midnight cleanup restores them.

**The DU areas.** The scheduler keeps the areas it has shown with DU since they last had a GC16 (`Scheduler::du_areas`, `DuAreas` in `du.rs`): press and release inks, and every DU update, such as the clock's digits. It is a list of 32 areas, made at start. An area that overlaps or touches another joins it, as their union. A GC16 show removes every area it holds; a whole-screen one empties the list. If the list is full, a `whole` flag says the whole screen may hold DU, and nothing is dropped. The boxes that are black and white are a separate list in the pipeline, as they must be exact: they end as above, not at a GC16 over them. So a cleanup reads both lists.

**The midnight cleanup.** On the first draw of each new local day (`dashboard::cleanup_due`: the date is later than that of the last cleanup, whatever the labels say or the add-on has sent), in the same pass as the change, `Runner::clean_up` restores everything that is not antialiased. The boxes end and are drawn as the page is (`Pipeline::release_boxes`); nothing is sent for that draw, as the GC16 covers it. Then every box, every DU area and every update still waiting is aligned and sent as GC16. The caller names rects that join what meets them into one update: the dashboard passes the clock's slot, so the digits and the names are always one GC16, however far apart their first changed glyphs are. With more than four areas, half the screen covered, or the DU list overflowed, it is one GC16 of the whole screen instead. Once they are shown, both lists are empty, unless a press was inked meanwhile, which lists its box and its area again. The cleanup's own areas are in a buffer made at start; the draw of the boxes allocates as any change does.

- A press is shown in full even if the finger lifts sooner (`Scheduler::wants`).
- The kept frame always holds the screen with nothing pressed. A look is drawn into the pressed frame, and a touch does not reach the Slint component until it lifts as a tap (`Runner::step`). So nothing is swapped in or out of the kept frame, and a change during a hold is drawn into it like any other.
- The firmware loads everything into one image buffer. An update over a control's area overwrites the look waiting there, so that control is out of date and takes no touch until its look is taken and loaded again (`Scheduler::update`, `Scheduler::set_controls`). A control with no update over it keeps its look.
- An update over a pressed control waits for its release. A GC16 update over the control's whole area is that release, once the finger is up and the press's ink has run: it goes in the release's place and shows the page there, so a tap that turns the page costs no waveform of its own.
- Nothing is read from the pressed frame outside a live look's area, and the frame is grey outside them so that a test shows it if anything is.

**The order of commands.** `Scheduler::step` sends one command at a time (a table switch, a load or a display) and none while the controller is busy, since it ignores a display command during a waveform. Its order:

1. the displays of an update already loaded, so nothing comes between an update's load and its ink;
2. a press, then a release, the longest waiting first;
3. the real table, for a held control's release;
4. the oldest update, on the real table;
5. a look that is not in memory, the held control's first;
6. the fast table again, once no press is in progress.

`Runner::step` calls the scheduler before it draws anything, so a press or a release starts ahead of any drawing. A change only notes that its looks are due; `step` takes them once no update waits for a command, even behind a waveform that is running, so the update's ink runs while they are drawn. On the device a page's looks take about as long as its draw. A touch reported before that step takes them at once: it presses the page as it now is.

## The clock

A minute is one DU update, with no flash.

- The time's digits sit in a cut zone: black and white from the first page on, so a changed digit never ends grey. The zone runs from the slot's left to 16 px past the time's block.
- The digits are proportional, so the time is one block anchored on its separator. The block is as wide as the widest hours the hour format can show, the separator and the widest minutes (00 to 59), measured by advance. In it the hours end against the separator, which never moves, and the minutes start after it. The weekday and date start 32 px after the block, so the gap after narrow minutes is wider.
- A new minute changes only the minutes' text. The update is the tight box of the pixels that changed: the last digit alone, or both minute digits. The hours and separator are untouched. The weekday and date draw again to the same greys, so they add nothing.
- A new hour changes the hours, and the minutes if they change: one DU update over both, or one for each, inside the zone.
- The runner takes a minute through `change`. Queued with a page's GC16, a minute inside it is absorbed into it, and one ahead of it is replaced by it.

What flashes, as GC16: the midnight cleanup, one GC16 over the clock's digits and names (and any other area left in DU or black and white), which includes the day's names changing. Every other minute is DU over the hours and minutes; a change in the hours' digit count (10:00 and 1:00 in 12-hour, 0:00 in 24-hour with no leading zero) moves nothing outside the cut, so it is DU. Nothing else flashes.

## Text

- The firmware accepts any valid locale pack in the partition that holds every font the styles need, by role (`sans`, `serif`, `emoji`) and weight slot (400, 500, 700: what the styles ask for, whatever weight the file itself has). A pack's fonts must also pass a check of their tables. The check runs on core 0 while the panel is set up, at a priority below everything but the idle task. Otherwise it logs an error and draws every style in a built-in Latin-only font, never a mixed set.
- Text is antialiased. An edge pixel rounds to one of the 16 levels, so an update that draws text ends grey and is shown with GC16.
- A pressed look is an exception, and so is text in one of the component's cut areas: the cut makes it black and white, and an update that changes only that text is DU.

## Pictures

- A picture zone (`Zones::pictures`) is dithered to the 16 levels with a 4 × 4 ordered matrix, so smooth tones don't band.
- The dither is table lookups, four pixels to a word. For each row phase there are four tables, one for each place in the word, and each holds the level already in its nibble, mirror included: `word = T0[g0] | T1[g1] | T2[g2] | T3[g3]` (`DITHER_WORDS`, `Panel::picture`).
- The tables are `const`, so they sit in flash: 16 KB, with nothing to build at start. They measured as fast there as the same tables in RAM.
- On the device a picture zone reduces in about 42 ns a pixel, as fast as plain pixels (measured).
- `Runner` passes no picture zones. The bench and the tests run this path.

## The bus

- A load's pixels go at the load clock and everything else, reads included, at the base clock. `Bus` is two devices on one SPI bus, one for each clock, and `It8951::load` switches to the load clock for the pixels alone (`it8951::LoadClock`). The clocks and what was measured at them are in [`hardware.md`](hardware.md#esp32-pinout); the comment on `LOAD_HZ` says what to fall back to.
- Pixels go out in chunks of 4092 bytes.
- The image address is written once, in `It8951::init`, not before each load. It holds (measured).

## Memory speed

The kept frame and Slint's larger allocations are in PSRAM, and the code, the fonts and the dither tables are in flash. `firmware/sdkconfig.defaults` runs both faster, each setting measured on the bench:

| Setting | Draws |
|---|---|
| PSRAM at 80 MHz | 9–18 % faster |
| 64-byte data cache lines | up to 11 % faster, at no cost in RAM |
| Flash in QIO at 80 MHz | 13–29 % faster |

`scripts/flash.sh` writes the same flash mode into the image. The CPU runs at 240 MHz.

## Where allocations go

`CONFIG_SPIRAM_MALLOC_ALWAYSINTERNAL` is 16: allocations of 16 bytes and up prefer PSRAM, smaller ones stay inside. Slint's item trees are thousands of 16–32 byte blocks, so a higher threshold made internal RAM use grow with each page's item count, and with Wi-Fi up a dense page left its PHY unable to allocate. At 256 the gallery's lowest internal free was 51.9 KB with Wi-Fi up; at 16 it was 109 KB, with every timing within about 2 %. The threshold is meant to rise again once internal RAM is freed elsewhere; the way to choose it is a bench sweep under load with Wi-Fi up.

## Measuring it

- `scripts/bench.sh` builds the firmware with its `bench` feature, flashes it and records `out/bench.log`. The cases run with no finger: the loops of `crates/bench`, which the desktop runs too (`cargo run -p bench --release`), and loads, page turns and a press on the panel.
- Each page's hash on the device must equal the desktop's (`cargo run -p desktop -- hashes`), so a faster draw that moves a pixel fails.
- `firmware/perf-budget` holds one `name value` a line. `scripts/budget-check.sh`, run by the bench, holds the log to the `device.` lines: ceilings on times, floors on free memory. Each is a bench run's measure plus some slack.
- The `ci.` lines count what the renderer does on the model: scene walks, pixels loaded, controller commands. `desktop/tests/budget.rs` checks them in `cargo test`. It reads only counts and the model's own clock, so they never flake.
- `FEATURES=bench,clock scripts/bench.sh 1500` adds the SPI clock test, which reads loads back at each clock.
- `FEATURES=bench,profile scripts/bench.sh` splits each page's cold and warm draw, and each page turn's draw on the panel, into the scene walk (Slint's own work, less the parts below), blending, the reduce and the compare (`crates/profile`); the compare only runs in the pipeline, so it reads 0 in the page draws and shows in the turns. Each timer reads the clock twice, so the parts carry their own cost, which the log states; the budget is not checked.
