# letocons

> **Branch `allia`:** the desktop GUI (`letocons-gui`) and the Android app read meter photos **only with AI** (no local OCR). The desktop GUI uses Google Gemini; Android supports **Gemini, OpenRouter free vision models, and automatic Gemini → OpenRouter free fallback**. Local OCR for photo meters (Tesseract in the GUI, ML Kit on Android) has been removed from these photo workflows, and a Gemini API key is required to read photos. The legacy TUI (`letocons`) is unchanged on this branch and still uses OCR.

**Meter consumption monitor with a native desktop GUI (Rust + egui), a btop-style TUI on Linux and an Android app — branch `allia`: photo meters read only with Gemini AI.**

letocons tracks electricity (kWh) and water (m³) meters from daily readings. It reads values from photos with Google Gemini AI (serial/meter match and reading, always with mandatory human confirmation, plus a large zoomable photo viewer in the GUI) or manual entry, keeps an audit copy of each photo for 90 days, charts consumption (regular charts in the GUI, Unicode braille in the TUI), prices usage with editable CFE-style block tariffs or flat water tariffs, warns about missing days / targets / anomalies, and exchanges data with Android through a single `.letocons.zip` file.

The repository ships with **neutral demonstration data** only: four made-up meters, 28 readings, no photos and no personal information.

```
 ▌letocons  consumo de medidores                         coppernight · 21 dic 2026 · 19:10
 1 Resumen  2 Gráficas  3 Historial  4 Medidores  5 Costos  6 Metas  7 Fotos  8 Importar  9 Ajustes
╭ Medidores · 4 ───────────────────╮╭ Medidor seleccionado ───────────────────────────────────────╮
│● Casa Electricidad   12080 · 21 dic││Casa Electricidad  ·  Electricidad  ·  digital             │
│● Solar Bidireccional                ││Registro: Consumo (1/1)  ·  Última lectura: 12,080 kWh ... │
│● Agua Casa           122.010 · 21 dic││                                                        │
│● Casa Analógico                     ││                                                        │
...
```

## Status

| Piece | Status |
|---|---|
| Linux TUI (Arch / Omarchy / Hyprland) | Built and exercised: dashboard, braille charts, calendar heatmap, history, meters/registers, costs, targets, batch photo serial/reading OCR confirmation, CSV/Excel import, backups, settings, help |
| Desktop GUI (Rust + egui, Linux) | Built and exercised: meter tree, dashboard, charts (day/week/month, lines/bars, hover), history table editor, meters/registers/groups, costs/tariffs/billed periods, targets, single-step AI-only (Gemini) photo review with skip photo, duplicate-photo warning, large zoom/pan/rotate viewer and automatic serial/meter + reading fill, import/export, settings, Español/English, Omarchy theme |
| Rust core (`letocons-core`) | Schema, interpolation, aggregation, tariffs, forecasts, anomalies, targets, braille charts, serial-number matching (OCR-confusable/fuzzy with ambiguity detection), CSV/TSV/XLSX/ODS import, CSV export, `.letocons.zip` bundle, tests |
| Android app (AI photo reading) | Kotlin + Jetpack Compose + Gemini / OpenRouter free vision AI photo reading with provider selector + fallback (no local ML Kit OCR on branch allia); release APK attached to GitHub Releases; seeded, navigation, quick-reading intent and bundle round-trip smoke-tested on an emulator |
| Daily reminder | `letocons remind` + `systemd --user` timer (`contrib/systemd/`) |
| Hyprland | Live Omarchy theme following, `notify-send` alerts, floating/blur/opacity window rule and `SUPER + ALT + L` binding (`contrib/hypr/`) |
| Cloud / Tailscale sync | **Out of scope** — local-first. Android and desktop sync over the local LAN (or exchange `.letocons.zip` files); there is no cloud service. |
| Windows | Not packaged/tested; the TUI and egui GUI are expected to compile with Rust on Windows |
| Standalone graphical desktop app | Built as `letocons-gui` (`crates/letocons-gui`, Rust + egui): shares the same SQLite DB, config, audit photos and `.letocons.zip` format with TUI and Android |

## Install on Linux (Arch / Omarchy)

Dependencies:

```bash
sudo pacman -S --needed rust tesseract tesseract-data-eng imagemagick libheif libnotify
```

- `tesseract` is only used by the legacy TUI on this branch; the desktop GUI and Android read photos only with Gemini (no local OCR).
- `magick` (ImageMagick) converts HEIC/HEIF photos for viewing/upload to Gemini.
- `notify-send` (libnotify) is used for desktop notifications.
- `xdg-desktop-portal` (usually already present on Omarchy) provides the native file/folder dialogs used by the GUI.
- `foot` is used by the Hyprland binding (Omarchy's default terminal).

Install for the current user:

```bash
git clone https://github.com/letoloke/letocons.git
cd letocons
./scripts/install.sh --timer --hyprland
```

What it does:

- builds `target/release/letocons` and `target/release/letocons-gui`, installs both to `~/.local/bin/`, and installs a desktop launcher entry `~/.local/share/applications/letocons.desktop`;
- seeds the neutral demo database on first run (4 demo meters, 28 readings, no photos);
- with `--timer`: installs and enables `letocons-remind.timer` (daily at 09:00 local, catches up if the machine was off);
- with `--hyprland`: installs `~/.config/hypr/letocons.lua`, adds `require("hypr.letocons")` to `hyprland.lua` (backup first), reloads Hyprland and checks `hyprctl configerrors`.

## Daily use (TUI)

```bash
letocons              # open the TUI
letocons doctor       # paths, counts, tools, a quick cost check
letocons --help       # all commands
```

Keys (also in `?` inside the app):

| Section | Keys |
|---|---|
| Global | `1`–`9` / `Tab` tabs · `[` `]` previous/next meter (tree order, both kinds) · `r` next register · `Esc` back to Resumen (never quits) · `?` help · `q`/`Ctrl+C` quit · mouse: tabs, meter tree, wheel |
| 1 Resumen | always-visible left **Meters · N** tree (click any meter, or `↑`/`↓`/`[`/`]` to switch) · `Shift+↑`/`Shift+↓` reorder selected meter · `v` toggle group view ↔ single meter view · `a` add reading · `f` photos · `i` import · `g`/`Enter` charts · `c` costs · `t` targets · daily bars cover the last 7 days (electricity orange `#EFB18B`, water blue) |
| 2 Gráficas | left **Meters · N** tree focused by default (`↑`/`↓`, `[`/`]`, click to switch) · `g` Día → Semana → Mes · `m` braille line ↔ bars · `c` compare consumption registers of the same kind · `←`/`→` move window · `Inicio` today · `a` add reading |
| 3 Historial | left **Meters · N** tree focused by default (`↑`/`↓`, `[`/`]`, click to switch) · `k`/`j`/`PgUp`/`PgDn`/`Home`/`End` select reading · `a` add · `e` edit · `d` delete · `s` open History sheet editor (`Esc` closes the sheet back to History, then next `Esc` returns to Resumen) · `r` register |
| 4 Medidores | left **Meters · N** tree focused by default (click a meter or `↑`/`↓`) · `←`/`→` switch tree ↔ registers panel · `g` manage groups (add/rename/delete) · `a` new meter · `n` new register · `e` edit (including Grupo) · `d` delete |
| 5 Costos | left **Meters · N** tree (click or `↑`/`↓`/`[`/`]`) · `t` edit tariff (blocks, IVA, fixed charge, flat price, export credit, cycle anchor/days) · `p` add/update a billed period |
| 6 Metas | `↑`/`↓` choose · `a` new target, `e` edit, `d` delete · alerts at 90% and 100% |
| 7 Fotos | `Enter` focuses the paths field (until then `1`-`9`/`Tab` still switch sections) → drag/paste one or more photos/folder → `Enter` starts the batch · `Esc` leaves the field · per photo: choose which detected number is the serial (`Tab`/`Shift+Tab`), verify meter (`←`/`→`, `Enter`) · then verify each reading using `Número OCR` · `Alt+Enter` new input line · `o`/`Ctrl+O` opens the photo |
| 8 Importar | `Enter` focuses the file field (until then `1`-`9`/`Tab` still switch sections) → drag/paste a CSV/TSV/XLSX/XLS/ODS path → `Enter` previews → `Enter`/`y` applies · `Esc` leaves the field |
| 9 Ajustes | `b` backup folder · `k` snapshots kept · `t` notifications · `d` daily automatic backup on open · `l` language (Español/English) · `c` backup now · `p` purge old photos · `e` export CSV · `z` export bundle · `i` import bundle |

### Batch photos, serial identification and reading confirmation

1. Open **7 Fotos**. Press `Enter` to focus the paths field (before that `1`-`9` and `Tab` still switch sections), drag one or more photo files (or a whole folder) into the terminal, or paste paths one per line, then press `Enter` to start the batch (`Alt+Enter` inserts another input line; `Ctrl+U` clears). Folders are scanned recursively for image files; up to 300 photos per batch.
2. **Step 1 — assign each photo to a meter, one by one.** For every photo OCR scans **all numeric-looking tokens**. The assignment modal includes an inline terminal **photo preview** (Unicode half-block color image; wide terminals) and lists every detected number with confidence and rough position; use `Tab`/`Shift+Tab` (or `s`/`S`) to choose which number is the serial, and the serial matcher/meter suggestion updates for that token. A unique exact/confusable match is preselected; an ambiguous or missing match warns and requires you to choose. Confirm with `Enter` or correct with `←`/`→`; `o` opens the photo in the system viewer to compare the label.
3. **Step 2 — verify the readings as usual.** Once every photo has a meter, the app opens the reading confirmation for each photo with an inline terminal photo preview (half-block color), that meter preselected: OCR candidates plus a **Número OCR** field listing every detected number (use `Tab` to focus it, `←`/`→` to choose the reading; `Valor` is filled and remains editable), date from the photo EXIF capture date (`DateTimeOriginal`/`DateTimeDigitized`, falling back to filename `AAAAMMDD_hora` or today), value and note. Candidates that go backwards or are implausible for the elapsed days are discarded as proposals; first readings and analog meters start empty on purpose. Confirm or correct, then `Enter` saves and advances to the next photo.
4. **Nothing is saved without confirmation.** Confirming copies the original into the audit store and links it to the reading. Photos are purged after 90 days in both the data folder and the backup mirror; readings remain. `Esc` cancels the rest of the batch (readings already saved are kept) and reports how many were saved.

**Bidirectional meters (MIAL CP-20SE-12S / CFE):** the small LCD register code next to `kW` identifies the counter: **`1` / `01` = received/consumed energy (Importación/Consumo)** and **`23` (or `2` / `2.8.0` on some models) = delivered/exported energy (Exportación)**. In the reading verification step (desktop and Android), OCR looks for that code beside the large reading and preselects the matching register (Consumo or Exportación) for bidirectional meters; the register chips still let you override it manually. Both counters are cumulative — record them separately, never as a negative value.

**Meter not in the database?** In the Step 1 assignment dialog you can create it on the spot without cancelling the batch: on desktop press **`n`**; on Android tap **“＋ Crear medidor nuevo con esta serie”**. The new-meter form opens prefilled with a best-effort serial suggestion from the photo (the printed `CFE <core>` pattern, or the token before the CFE model code `F623`, preferring the barcode line; otherwise a plausible serial token or an 8+ digit candidate). Edit the name, kind (Electricidad/Agua), serial, meter type, decimals and group as needed, confirm, and the new meter is created with its Consumo register and default tariff, assigned to the current photo, and the batch continues to the next photo (or Step 2 for the last one). Cancelling the form returns to the same assignment dialog without changing anything. Like Android, the desktop batch works even when the database has no meters yet: the first photo can create the first meter. For unmatched photos the desktop does full label-OCR passes in the plausible orientations and prefers the upright/CFE-serial orientation, so the new-meter form gets the printed serial instead of rotated OCR noise.

**Android single-step AI photo review (branch `allia`):** each photo is reviewed on **one screen** — the serial/meter match and the reading verification are together. When the photo opens, Gemini automatically reads the serial/meter, reading and register code and applies them to the editable fields; there is no local OCR/ML Kit. Review/correct and confirm once to save both. Every photo has an **Omitir foto / Skip photo** button. If the same photo (SHA-256) was already analyzed and registered, a warning banner shows the previous meter/date/reading and offers **Saltar esta foto / Skip this photo** (you can still continue and update it if needed).

**Processing indicator:** after pressing `Enter` to scan a photo (and while each next batch photo is analyzed), the TUI shows a **`Procesando foto · …`** busy overlay with `⏳ Analizando foto i/N…`, the OCR stage and a please-wait message; it stays visible while Tesseract runs.

**Rotated photos are handled automatically.** Phone EXIF orientation is applied first; then the app tries 0°/90°/180°/270° with label OCR and chooses the orientation that gives the best serial evidence (falling back to the orientation with the most readable text). The chosen rotation is reported in the assignment dialog (e.g. "rotada 270° para OCR" / "corregida 270° para OCR"), the preview is shown upright, and the same upright orientation is reused for the reading-OCR pass. If a photo is tilted at an arbitrary angle rather than a multiple of 90°, it may still need manual help.

Matching details (`crates/letocons-core/src/serial.rs`):

- Serials are normalized to uppercase alphanumerics and matched against OCR tokens, concatenations of 2–4 adjacent tokens, and flattened text for serials of 6+ characters.
- **Optional `CFE` prefix:** CFE nameplates print the serial as `CFE <core>` (for example `CFE ABC123`), surrounded by model/barcode text. The matcher strips a leading `CFE` (with or without separators/spaces, or concatenated as `CFEABC123`) from both stored serials and OCR tokens, so `CFE ABC123`, `CFE-ABC123`, `CFEABC123` and a stored core `ABC123` all match the same meter. The prefix is ignored for fuzzy comparison too, so near serials remain distinct. You can store a meter serial with or without `CFE`; existing `ABC123` entries keep working unchanged.
- OCR confusions are canonicalized (`0/O/Q/D`, `1/I/L`, `2/Z`, `5/S`, `6/G`, `7/T`, `8/B`) so e.g. `DEMOB53` matches `DEMO853`.
- Short edit distances are accepted only when close in length; a tie between multiple meters is marked **ambiguous** and never preselected.
- Water meters whose serials are embossed/tilted may not be read; the human then selects the meter from the photo. On branch `allia` the desktop GUI and Android send the photo to Gemini for reading; the legacy TUI still uses Tesseract.

Reading OCR on the desktop:

- **Seven-segment LCD reader** (Rust): adaptive local thresholding, dilation, connected components, digit grouping and segment decoding, with a small parameter ensemble and voting. It can read clear LCD displays and returns nothing when noisy/blurred.
- **Tesseract fallback** (four preprocessing variants, numeric scoring, barcode/noise rejection) for other printed/rolling digits.
- **Analog dial meters are manual**; mechanical water readings are best-effort and always confirmed or typed manually.
- OCR proposals are suggestions only. A wrong proposal is rejected by the human (or can be overwritten), and confirming against the photo is mandatory.

No real meter photos are distributed in this repository; the demo seed contains no photos.

### Spreadsheet CSV export/import

`Exportar CSV` on desktop/Android (`letocons export FILE.csv`) now writes the table-style layout:

```csv
Date,ABC123,DEF456,Agua 25-15209999
2026-12-18,16191,20206,6262
2026-12-19,16192,20221,6267
```

- `Date` column plus one column per enabled register, rows sorted by date, blank cells for missing readings.
- Electricity columns use the meter serial with any optional `CFE` prefix removed; water columns use the meter name without its trailing brand parenthetical; meters with several registers append the register name (`DEMO-02 Importación`).
- **The same CSV imports back** on desktop (`Importar`/`letocons import`) and Android (**Ajustes → Importar lecturas CSV**). Columns are matched to existing meters by serial/name (including `Agua <serial>`), model/register combinations; unmatched columns create new meters (`agua`/`water`/`m³` → water). Missing cells are skipped; existing reading on the same date is updated.
- CSV still accepts quoted fields and numbers with `$`, thousands separators and units; generic wide CSV/Excel imports from other spreadsheets also work as before.

### Spreadsheet-style editor (desktop and Android)

Edit readings and meter data directly in a grid instead of one dialog per value:

- **Desktop:** in **3 Historial** press **`s`**. The sheet shows the selected meter/register's readings (ascending) plus a blank new row. Columns: **Medidor | Grupo | Serie | Registro | Fecha | Valor | Nota**. `↑↓←→`/`hjkl` move, `Enter` edits the cell, `Enter` commits, `Esc` cancels cell edit, `a` starts a new row (type the date, `→`, then the value), `d` deletes the row, `s`/`Esc` returns to the list. Changing Medidor/Grupo/Serie updates the meter; Registro renames the register (duplicates rejected); Fecha moves the reading (date collisions rejected); Valor/Nota update the reading. Every commit is saved and backed up.
- **Android:** **Historial → ▦ Hoja** (or **Ajustes → ▦ Hoja de cálculo**). Tap any cell to edit it; the same columns and rules apply (Medidor/Grupo/Serie/Registro affect the selected meter/register, Fecha/Valor/Nota affect that reading). Horizontal scroll shows all columns; the last row button adds a reading with date/value/note; the trash cell deletes a reading with confirmation. Changes are saved immediately and refresh all screens on close.

### Meter groups (locations)

Meters can be assigned to a **grupo / ubicación**. Groups are **kind-scoped**: the same group name can exist independently for **Electricidad** and **Agua**, and no screen, filter, chart, chip, selector, count or export ever mixes meters of both kinds under one group. This demo build ships with neutral preset groups **Casa, Oficina, Local, Jardín** (plus **Sin grupo**) for each kind; real presets or custom values travel with imported bundles.

- **Data model:** the group name is still stored in each meter's `location` field, namespace-scoped by the meter's `kind`. Each kind has its own ordered group list in the SQLite database (`meta.groups` JSON `{ "electricity": [...], "water": [...] }`), Android's `letocons.json` (`groups.electricity` / `groups.water`) and `.letocons.zip` bundles. Legacy flat `meta.groups` arrays and old flat bundle `groups` arrays are migrated/imported by mapping the list into both kinds while preserving every meter's own `location` and readings; each kind also keeps its presets plus the non-empty locations already present on meters of that kind.
- **Desktop TUI:** **1 Resumen**, **2 Gráficas**, **3 Historial**, **4 Medidores** and **5 Costos** share an always-expanded **Meters · N** left tree ordered **Electricidad / Agua → grupo → medidor** (`Sin grupo` last in each kind). Every active meter of both kinds is always visible. Click any meter in the tree (or use `[` / `]`) to switch it across all tabs; **click a group row** to select the whole group and show its combined data, or use `{` / `}` to cycle groups, or press `v` to toggle the combined group view of the selected meter's group. Combined group views work on **Resumen** (cards, 7-day chart, alerts/targets for all group meters) and **Gráficas** (one combined series). Create/edit a meter (`4 Medidores` → `a`/`e`) offers only groups of the selected kind; changing kind refreshes and resets the group picker. The group also appears in the meter detail, history header and help overlay.
- **Android:** **Inicio/Gráficas/Historial/Foto** show a **Grupo** chip row with counts for non-empty groups of the selected meter's kind (preset order, `Sin grupo` last). Tap a group chip to select that whole group and view its combined data: **Inicio** sums all group meters into one set of cards, 7-day chart and per-register missing-reading alerts; **Gráficas** draws one combined series and combined heatmap; **Historial** lists readings from all group meters/registers. Tap a meter chip to return to a single meter. `MeterChips` receives only that kind's meters and groups. **Ajustes → Grupos** has **Electricidad / Agua** tabs with per-kind lists and counts, plus **＋ Nuevo grupo**, **Editar** and **Borrar**. **Ajustes → Medidores y grupos** lists meters per kind. **Añadir medidor**, **Editar medidor** and **Crear medidor desde la foto** offer only groups of the selected kind and reset the group selection when kind changes. The sheet editor (`▦ Hoja`) has a **Grupo** column whose picker uses the meter's kind.
- **Manage groups (add / rename / delete):**
  - **Desktop TUI:** on **4 Medidores** (or **9 Ajustes**) press **`g`** to open **Grupos / ubicaciones**. `←`/`→`/`Tab` switch **Electricidad ↔ Agua**; `↑`/`↓` choose, **`a`** adds a group for the active kind, **`e`**/`Enter` renames it, **`d`** deletes it with confirmation. A duplicate is rejected only within the same kind; the same name is allowed in the other kind. Renaming updates only meters of that kind; deleting leaves only that kind's meters in **Sin grupo**. Each change creates a backup.
  - **Android:** **Ajustes → Grupos** tabs isolate the same rules per kind; renaming/deleting affects only meters of that kind; **＋ Nuevo grupo** creates a group in the active kind. The group lists live in `letocons.json`, are exported/imported in `.letocons.zip`, and immediately feed the kind-scoped group chips, meter dialogs and spreadsheet picker.
- **Combined group view (desktop):** select a group directly by clicking its row in the left tree (or press `{` / `}` to cycle groups); this switches to the combined view of that group's meters. The **Resumen** tab shows combined cards (last day, last 7 days, month + forecast, current cycle cost), a combined 7-day bars chart, and alerts/targets/missing-reading dates for every meter/register in the group. **Gráficas** shows a combined day/week/month chart for the same group. Press **`v`** to toggle group ↔ single-meter view. **`Shift+↑` / `Shift+↓`** on Resumen moves the selected meter up/down in the tree (persisted in `sort_order`, with backup).
- Custom group names already present on meters of a kind are preserved in that kind's selectors; unknown imported locations become selectable groups in the meter's kind automatically.

- **Always-visible meter tree:** the left **Meters · N** panel is a tree with **Electricidad** and **Agua** sections, each group folder expanded by default (`▾ Electricity (3)`, `  ▾ Antillas (2)`, `    ● an1  26526 · 24 Dec`). All active meters stay listed at all times so you can switch between them with a click or `[`/`]`/`↑`/`↓` without filtering anything out; selecting a water meter leaves every electricity and water meter visible. Switching tabs resets focus to the meter tree by default.

### Language (Español / English)

- **Desktop TUI:** open **9 Ajustes** and press **`l`** to switch between Español and English immediately. The choice is saved as `language = "es"` / `"en"` in `config.toml` and applies to menus, screens, forms, help, overlays, toasts and desktop notifications. User data (meter names, serials, locations, paths, photo names) is protected and kept verbatim in both languages; CSV/bundle data is never changed by the UI language.
- **Android:** **Ajustes → Idioma** has **Español** and **English** chips. The whole interface, dialogs, help text and home widget switch immediately and the choice is persisted in the app's private settings on the device. User data names are preserved verbatim.
- Default is Spanish; the language only affects display, not stored readings, exports or backups. The public demo APK uses the same built-in English dictionary; labels for technical formats (`.letocons.zip`, CSV headers, serials) stay unchanged.

### Photo capture date for readings

- Both apps read the photo's EXIF capture date/time and use its calendar date as the proposed reading date in the photo verification step. The full timestamp is stored in the local audit photo record (`taken_at`); audit photos themselves never travel in `.letocons.zip` bundles.
- Precedence: **EXIF `DateTimeOriginal` → `DateTimeDigitized` → `DateTime`**, then a date embedded in the filename (`20YYMMDD...`), then today. The date remains editable before confirming the reading.
- Android uses AndroidX `EXIFInterface` (JPEG/PNG/WebP/HEIF as supported by the device); the desktop Rust parser reads JPEG APP1 and TIFF EXIF directly (HEIC without readable EXIF falls back to filename/today). The assignment preview shows the detected photo date; older photos without metadata still work.

### Import formats

`Importar` (and `letocons import FILE`) accepts CSV/TSV/XLSX/XLS/ODS.

- **Wide**: `Fecha, Casa, Solar, Agua nueva` — one column per meter/register. Headers are matched by meter name, serial, register name, or `meter register`. Unmatched non-empty columns become new meters (`agua`/`water`/`m³` in the header → water, otherwise electricity).
- **Long**: `fecha, medidor, registro, valor, nota` — the same layout as letocons' CSV export. `--meter NAME` sets the default meter for single-meter files.
- Dates: `2026-03-15`, `2026/03/15`, `15/03/2026`, `15-03-2026`, `15.03.2026`, `20260315` or Excel serial dates.
- Numbers tolerate `$`, thousands separators, `kWh`, `m³` and spaces. Rows with invalid dates/values are skipped and reported.
- A preview shows counts and warnings before anything is written; applying creates an automatic backup.

### Cost model and defaults

Default electricity tariff (editable per meter):

| Block (cumulative kWh per cycle) | Price |
|---|---|
| first 350 kWh | $1.010 / kWh |
| next 450 kWh (up to 800) | $1.171 / kWh |
| next 400 kWh (up to 1200) | $1.505 / kWh |
| remainder | $4.016 / kWh |

- IVA 16% on the energy cost.
- Fixed charge $148.22 per cycle (the bill's DAP), counted once for each cycle **whose start date falls inside the queried range**.
- Export registers (e.g. a solar feed-in register) are credited at the editable `Crédito exportación` $/kWh, after IVA on consumption.
- Water default is a flat $/m³ tariff; it starts at **$0** until you set the price in `Costos → t`.
- Cycles: fixed length, default 60 days from `2026-01-01` (editable). A billed period entered with `p` (end exclusive, like a utility bill) overrides the fixed cycle for those dates.
- Unit-test check: 1,000 kWh in a cycle starting inside the range → energy $1,181.45, IVA $189.032, fixed $148.22, total **$1,518.702**.

A meter's cost combines all its enabled `Consumo` registers (tiers apply to the meter); `Exportación` registers give credit; `Otro` registers are only graphed.

### Missing days, reminders and interpolation

- Consumption attributed to date D is the usage between the reading on D and the next known reading. Missing cumulative values between two known readings are linearly interpolated, so the gap is filled with the average daily consumption between those readings. Interpolated days are flagged (`~`) in charts and counts.
- Days after the latest reading are **never invented**. The dashboard reminds you when the latest reading is 2+ days old (and for a meter created 2+ days ago with no readings at all).
- `letocons remind` sends one desktop notification per meter per day (deduplicated in the database). The systemd timer runs it daily at 09:00; `letocons remind --dry-run` previews.
- The TUI also sends notifications for target warnings/exceeded targets and recent upward anomalies, once per target period/state and once per anomaly date.

### Backups and photo retention

- **Automatic daily backup on app open:** when `daily_backup = true` in `config.toml` (default), every time the TUI opens it checks the local date and — at most once per day — creates a complete backup in the user-specified backup folder: a fresh SQLite snapshot (`VACUUM INTO`) plus a mirror of all local audit photos in `<backup_dir>/photos`. The last backed-up date is stored in DB meta (`last_daily_backup`), so reopening the app the same day does not duplicate the snapshot. Toggle it in **Ajustes (9) → `d`**; choose the destination folder with **`b`** (`backup_dir` in `config.toml`). The snapshot/photo retention rules below still apply.
- After every confirmed change the SQLite database is also snapshotted with `VACUUM INTO` into the backup folder (default `<data>/backups`, change with `Ajustes → b`). The newest `backup_keep` snapshots are kept (default 120, `k`).
- New audit photos are mirrored once into `<backup>/photos`.
- Photos older than 90 days are deleted from `<data>/photos` and `<backup>/photos`; the reading stays and loses the photo reference. Purge runs at startup, after photo confirmations and from `Ajustes → p` / `letocons purge-photos`.
- The backup folder can be any directory the user chooses; it is not a substitute for an off-machine backup.

### Hyprland / Omarchy integration

- **Theme**: the TUI reads `~/.local/state/omarchy/current/theme/colors.toml` and `theme.name`, polls for changes and re-applies colours live when you switch Omarchy themes.
- **Window rule** (`contrib/hypr/letocons.lua`): matches the `letocons` app-id with `float`, `size 1500 920`, `center`, `rounding`, `border_size`, `no_blur = false`, `opacity = "0.94 0.90"`.
- **Binding**: `SUPER + ALT + L` runs `foot --app-id=letocons -T letocons -e letocons`.
- **Notifications**: `notify-send -a letocons ...` goes through the session notification daemon.
- The TUI itself works in any terminal; the Hyprland pieces are optional.

## Desktop GUI app (`letocons-gui`)

The regular desktop app is a native Rust + egui window. It uses the same SQLite database (`letocons.db`), `config.toml`, audit photos and `.letocons.zip` format as the TUI and Android, so anything you already recorded in the TUI appears in the GUI immediately and edits made in one are visible in the other.

```bash
letocons-gui                          # open the graphical app (also in the app launcher as "letocons")
letocons-gui --photos IMG1 IMG2 ...   # open directly on the Fotos tab and start a photo batch
letocons-gui --data-dir DIR --config FILE
```

- **Left meter tree**: always visible, grouped by kind (Electricidad / Agua -> group -> meter), with the same electricity orange / water blue dots as the charts. Click any meter to switch across every tab, or click a group row to select the whole group and view its combined data on Resumen and Gráficas.
- **Resumen**: meter or group header, last reading status, cards for last day / last 7 days / month with forecast / current cycle cost, *Consumo diario · últimos 7 días* bar chart (falls back to the last 7 available days when old data is outside the window), and alerts/targets. Missing-reading alerts list and number each missing date (`1. 29 dic 2026`, `2. 30 dic 2026`, …), showing the total count in the heading (up to 31 dates shown, then the remainder count). With a group selected, every card and chart is the combined sum of the group meters and alerts cover each meter/register in the group.
- **Gráficas**: day / week / month aggregation, lines or bars, hover tooltip with date and value, register selector. With a group selected, shows a single combined series for all group meters.
- **Hojas**: spreadsheet tab after Gráficas to edit every meter and reading: click Medidor/Tipo/Grupo/Serie to edit the meter, Registro to edit the register, Fecha/Valor/Nota to edit that reading, or use Borrar / ＋ Nueva lectura / ＋ Nuevo registro. Changes save immediately and create a backup.
- **Historial**: table of readings with date, value, usage delta, source, note and linked photo; add/edit/delete with validation and automatic backup.
- **Medidores**: meter details, add/edit/delete meters, registers (Consumo / Exportación / Otro, enabled flag), and kind-scoped group management.
- **Costos**: current cycle consumption, energy, IVA, fixed charge, export credit and total; tariff editor (flat or block tiers, cycle anchor/days, feed-in); billed periods list and add/delete.
- **Metas**: targets with progress bars and Ok / Warning (>=90%) / Exceeded state; add/edit/delete.
- **Ajustes**: Español/English toggle (same `language` setting), data paths, (all desktop edit popups close with **Esc**, the **✕** button, or by clicking outside the window), backup folder picker, backups to keep, automatic daily backup, notifications toggle, backup now, purge old photos, **Backup completo y borrar todo…** (see below), CSV/Excel import with preview, CSV export, `.letocons.zip` export/import, counts/about.
- **Keyboard**: `1`–`8` switch tabs; when no text field is focused, `Enter` saves the current photo review and `Esc` cancels the batch. The Omarchy theme palette (`colors.toml`) is followed automatically.

**AI photo reading on this branch (no local OCR):** configure **Ajustes -> Análisis con IA · Gemini / OpenRouter**. The desktop GUI uses Google Gemini (`GEMINI_API_KEY` or the key in Settings; default `gemini-3.5-flash-lite`; settings card has a clickable **https://aistudio.google.com/apikey** link). **Android supports a provider selector**:
- **Gemini** — key from **https://aistudio.google.com/apikey**, default `gemini-3.5-flash-lite`
- **OpenRouter (free)** — API key from **https://openrouter.ai/keys**, using only free vision models whose id ends in `:free` (for example `google/gemma-4-31b-it:free`); browse current free vision models at **https://openrouter.ai/collections/free-models** and OpenRouter docs at **https://openrouter.ai/docs/quickstart**
- **Automatic fallback (Android)** — when Gemini is primary, “Fallback: if Gemini fails, use OpenRouter free” retries the same photo on the selected OpenRouter free model if Gemini fails (quota/404/network/invalid key). Free OpenRouter limits are about 20 req/min and 50 req/day (1,000/day after $10 lifetime credits); availability and terms can change. See **`docs/OPENROUTER.md`** for full instructions, links and troubleshooting.

In **Fotos**, each photo is sent automatically to the configured AI when opened/rotated; the structured result (serial, reading, bidirectional register code/role, meter kind/type, confidence and short explanation) is applied to the editable serial/meter, reading and register fields. **Nothing is saved automatically** and the human always confirms. The result card shows which provider/model answered. Keys are stored locally (`config.toml` on desktop, private SharedPreferences on Android) and are not included in bundles or backups. On Android the `INTERNET` permission is required for AI photo reading.

### GUI photo batch workflow

1. Open **Fotos** and drag one or more photos (or a folder) onto the window, use **Seleccionar fotos… / Seleccionar carpeta…**, or launch `letocons-gui --photos ...`. The large photo preview appears immediately; **Gemini automatically analyzes the photo in the background** to read serial/meter, reading, bidirectional register code and all editable fields.
2. **Viewer**: mouse wheel / pinch zooms, drag pans, **Ajustar** (or double-click) fits the photo, **Girar -90° / Girar +90°** rotate the photo and re-run the Gemini analysis at the chosen orientation. Photos are EXIF-normalized on load.
3. **Single review screen (`Revisión · medidor y lectura · solo IA`)**: review and edit the serial/meter match (exact/confusable/approximate score + ambiguity warning; pick a meter or **Crear medidor nuevo con esta serie**), bidirectional code/register, photo date, reading value and note. One **Guardar y siguiente ->** saves both the meter match and the reading plus the 90-day audit photo. Nothing is saved without confirmation.
4. **Gemini AI**: **Analizar de nuevo con IA (Gemini)** or **Reintentar con IA (Gemini)** re-runs the analysis; the result is applied to the editable fields on the same screen. If no Gemini key is configured, the app explains it and no photo can be auto-read (manual entry/correction and skip remain available).
5. **Skip and duplicates**: **Omitir foto** skips the current photo without saving (the header tracks saved/skipped counts). If the same photo (SHA-256) was already analyzed and registered, a yellow warning shows the previous meter/date/reading with **Saltar esta foto**; you can still continue and update it if needed.
6. Cancel the batch with **Cancelar lote** / `Esc`; already saved readings stay.

On branch `allia`, `letocons-gui` and Android do not use `letocons-ocr` or ML Kit: photo reading is Gemini-only. `letocons-ocr` remains only for the unchanged legacy TUI.

## Android app

Source: `android/` (package `com.letobank.letocons`). Requirements: JDK 17+ (Android Studio JBR works), Android SDK platform 36 / 37.2, network for the first Gradle dependency resolution.

**Easiest install:** download `letocons-android-0.8.2.apk` from the [Releases](../../releases) page, open it on the phone and allow installing from unknown apps (Play Protect may ask to install anyway). The official APK is signed with a dedicated release key, so future releases update over it directly.

**Automatic updates with Obtainium:** install [Obtainium](https://github.com/ImranR98/Obtainium/releases), tap **Add App**, paste `https://github.com/letoloke/letocons`, leave the APK filter empty and turn *Include prereleases* off. Obtainium will download the APK attached to each GitHub Release and offer updates when the version increases.

Build from source:

```bash
cd android
JAVA_HOME=/opt/android-studio/jbr ./gradlew :app:testDebugUnitTest :app:assembleRelease
# Release APK: app/build/outputs/apk/release/app-release.apk (signed if android/keystore.properties exists)
adb install -r app/build/outputs/apk/release/app-release.apk
```

### Android signing, versions and Obtainium

- Official APKs are signed with a dedicated RSA-4096 release key (certificate SHA-256 `3E:E3:8D:64:98:E3:06:EA:D2:1F:29:B4:DA:22:A0:65:F0:11:59:AD:2A:ED:46:FE:44:39:B1:E4:C0:F6:F2:99`) using APK Signature Scheme v2.
- Every release bumps `versionCode` and `versionName` in `android/app/build.gradle.kts`; release assets are named `letocons-android-<versionName>.apk`.
- The keystore and its passwords are **not in this repository**. A maintainer build needs an untracked `android/keystore.properties`:
  ```properties
  storeFile=/absolute/path/to/letocons-release.p12
  storePassword=…
  keyAlias=letocons
  keyPassword=…
  ```
  Without that file, `assembleRelease` produces an unsigned APK; debug builds stay debug-signed and cannot update over a release install.
- Obtainium tracks the repository URL above and installs newer releases over the existing app because the signing key and application id stay the same.
- v0.1.0 was a debug-signed prototype release and has been replaced. If you installed it, export your data, uninstall it, then install the current release (Android rejects the signature change).

- **Local data + AI photo reading (required)**: `filesDir/letocons.json` + `filesDir/photos/`; no server, no account, no telemetry. On branch `allia`, **every photo opened in Fotos is sent automatically to the configured AI** (Gemini, or OpenRouter free vision model; with optional Gemini → OpenRouter fallback) to read serial/meter, reading and register code; local OCR/ML Kit is removed. Configure keys in Ajustes → Análisis con IA: Gemini key at https://aistudio.google.com/apikey or OpenRouter key at https://openrouter.ai/keys (free model list: https://openrouter.ai/collections/free-models). Photos are never sent anywhere else.
- **Demo seed**: on first launch the app imports the bundled `assets/seed.letocons.zip` (4 demo meters, 28 readings, no photos). Import a package from the desktop to replace/extend it with your own data.
- **Tabs**:
  - **Hojas** (new tab after Gráficas): full spreadsheet to edit every meter/register reading in place. Tap a cell to edit Medidor (name), Grupo, Serie, Registro, Fecha, Valor or Nota; add readings, edit meter/register, or delete a row. Every change saves immediately.
  - **Inicio**: group chips (count per location) + meter/register chips; tap a **group chip** to select the whole group and show **combined data** for all its meters (summed cards: last day, last 7 days, current month + forecast + cost, current cycle cost; combined 7-day braille chart; per-register numbered missing-reading alerts, anomalies and targets). Tap a meter chip for the individual meter view. Missing-reading alerts list and number each missing date (`1. 29 dic 2026`, `2. 30 dic 2026`, …), showing the total count in the heading (up to 31 dates, then remainder). Buttons for manual reading and AI photo.
  - **Gráficas**: with a group selected, shows one combined series and combined heatmap for all its meters; otherwise day/week/month, line/bars braille chart, window paging, compare consumption registers of the same kind, stats, projection, anomalies and a month calendar heatmap.
  - **Historial**: readings for the selected register, usage per day, edit/delete, add manual reading.
  - **Foto (batches · AI only)**: camera (`TakePicture`) or multi-select gallery (`PickMultipleVisualMedia`, up to 50 per batch). When each photo opens, **Gemini analyzes it automatically** and fills serial/meter, reading and register code on one screen (large preview with pinch/pan zoom). Review/correct serial, meter, register, date, value and note; confirm once to save both. The **⟳ 90°** button rotates and re-runs Gemini (**Reintentar con IA** on failure); **Omitir foto** is always available; if the same photo (SHA-256) was already registered, a warning shows the previous meter/date/reading with **Saltar esta foto**. There is no local OCR; a Gemini key is required in Ajustes. Cancelling stops the rest while keeping saved readings; 90-day audit copy.
  - **Ajustes**: **Backup completo y borrar todo** panel (ZIP with full `letocons.json`, portable `bundle.json`, audit photos and manifest; re-read to verify; only if valid, wipe all phone data and LAN pairing while keeping AI keys), a duplicated **Exportar y enviar por LocalSend** button at the very top (same action as in *Intercambio con el escritorio*), **Sincronización LAN con el escritorio** panel (pairing link `letocons://connect?...` or server URL + token, **Probar**, **Guardar**, **Sincronizar ahora**, automatic sync every 30 s while the app is open, last sync time/status), language selector (**Español / English**, saved on device), **Análisis con IA · Gemini / OpenRouter** provider selector (Gemini / OpenRouter free), API keys + models for both, automatic Gemini → OpenRouter free fallback, clickable links to https://aistudio.google.com/apikey, https://openrouter.ai/keys, https://openrouter.ai/collections/free-models and https://openrouter.ai/docs/quickstart (keys stored only on device), **Grupos** manager (add/rename/delete), export/import `.letocons.zip`, export CSV, meters grouped by location, new meter, new target, active targets, about. Each meter row has **Editar** and **Borrar**: edit name, kind, serial, group, meter type, decimals and notes (works even with no readings); delete with confirmation removes the meter with its registers/readings/targets and unlinks audit photos (export a `.letocons.zip` first if you want a backup). Each meter can be assigned to a group from the new/edit dialogs and from the **Grupo** column of the spreadsheet editor. Tariff editing and billed-period editing are desktop-only in v1; they travel in the bundle.
- **Widget**: "letocons · lectura rápida" (3×2): shows the latest reading for the first active meter with readings, and one tap opens the app with the **Nueva lectura** dialog already open (`ACTION_QUICK_READING`).
- **Permissions**: the `INTERNET` permission is used to send photos to the configured AI provider (Google Gemini and/or OpenRouter) for AI photo reading on branch `allia`. Camera photos are taken through the system camera via `FileProvider`; no CAMERA permission is required.

### Full backup + wipe (separate on desktop and Android)

Both apps have their own **Backup completo y borrar todo** action; each one operates only on that app's local data and never wipes the other device directly.

- **What the backup contains:** a single `.zip` with the complete local database (`letocons.sqlite3` on desktop / `letocons.json` on Android), the portable `bundle.json` usable by the existing import flow, all audit photo files, and `manifest.json` with counts plus SHA-256 hashes for every entry.
- **Verification before wipe:** after writing, the app reads the ZIP back and validates the manifest hashes, counts, portable bundle and full database snapshot. If verification fails, **nothing is deleted** and the error is shown.
- **What gets wiped after verification:** meters, registers, readings, tariffs, targets, billing periods, custom groups/assignments, audit photos and local backup snapshots. The app is left completely empty (no sample seed on next launch). AI API keys are kept. The LAN sync token/pairing is reset so an already-paired phone cannot push old data back automatically; scan the desktop QR again to re-pair.
- **Desktop:** **Ajustes → Respaldos y mantenimiento → Backup completo y borrar todo…** (GUI, asks for the ZIP path) or **9 Ajustes → `r`** (TUI, path form).
- **Android:** **Ajustes → Backup completo y borrar todo → Crear backup completo y borrar todo…**, then choose the ZIP destination; the built-in confirmation explains the wipe before the file picker opens.

### LAN sync with the desktop (no LocalSend or cloud)

While the desktop app is running (`letocons-gui` or the TUI), it also serves a small LAN sync endpoint on port **8788** (change `sync_port` / turn it off with `sync_enabled = false` in `~/.config/letocons/config.toml`). A shared `sync_token` is generated on first launch and saved in `config.toml`.

- **Desktop GUI:** **Ajustes → Sincronización LAN con Android** shows the server URL, token, pairing link (`letocons://connect?url=...&token=...`) with copy buttons and a **scannable QR code** of that pairing link; enable/disable and change the port there. QR rendering uses the `qrencode` command (package `qrencode`); if it is missing the link/URL/token still work.
- **Desktop TUI:** **9 Ajustes** shows the same URL, token and pairing link; press **`y`** to toggle the server.
- **Android:** **Ajustes → Sincronización LAN con el escritorio**. Tap **Escanear QR** (the scanner is forced to portrait/vertical mode) and point the camera at the desktop QR code to pair instantly; or paste the pairing link with **Usar enlace** (the app also handles `letocons://connect?...` deep links), or type the URL + token manually. **Probar** checks `/api/ping`; **Sincronizar ahora** pushes the phone bundle to the desktop and pulls the merged desktop bundle back. With automatic sync enabled, the app does the same every 30 seconds while open (and on launch).
- **Merge rules** are exactly the bundle rules below: meters match by serial/name, registers by name, readings by (register, date) with newer `updated_at` winning, tariffs when newer; nothing is deleted and audit photos stay on each device.
- **Protocol:** `GET /api/ping`, `GET /api/export` (`.letocons.zip`), `POST /api/import` (`.letocons.zip`), all requiring `X-Sync-Token: <token>` (or `Authorization: Bearer <token>`). Plain HTTP without TLS — use only on a trusted local network; no cloud or Tailscale hop is used. Android allows cleartext HTTP (`usesCleartextTraffic="true"`) for the LAN endpoint.

### Exchanging data with the desktop

Both directions use `letocons-YYYYMMDD.letocons.zip` containing only `bundle.json` (no photo files or photo entries; audit photos stay on the device where they were captured).

1. **Android → desktop**: Ajustes → *Exportar paquete .letocons.zip* → save to Downloads → copy to the PC. On the desktop: `letocons bundle import FILE.zip` or `Ajustes (9) → i`. It previews counts, then applies.
2. **Desktop → Android**: `letocons bundle export FILE.letocons.zip` or `Ajustes (9) → z`; transfer the file to the phone; Android Ajustes → *Importar paquete desde archivo*.
3. Merge rules: meters match by serial (preferred) or normalized name; registers by normalized name; readings by (register, date) and only overwrite when the incoming `updated_at` is newer; tariffs when newer; billing periods by start date; targets by (register, metric, period); audit photos are local-only and are never exported or imported; each device keeps its own photos. Both apps implement the same rules.
4. CSV export and import work on both sides (desktop `Importar` / Android **Ajustes → Importar lecturas CSV**); columns match existing meters first and unmatched columns create new meters.

The bundle format is verified round-trip between the Android app and the desktop core in both directions.

## CLI reference

```
letocons [--data-dir DIR] [--config FILE] [COMMAND]

  tui                         Open the TUI (default)
  remind [--today DATE] [--dry-run] [--no-notify]
                              Send daily missing-reading notifications (systemd timer)
  import FILE [--meter NAME] [--dry-run]
                              CSV/TSV/Excel/ODS or .letocons.zip
  export FILE                 CSV, or .letocons.zip if FILE ends in .zip
  bundle export FILE [--since DATE]
  bundle import FILE [--dry-run]
  seed                        Load the neutral demo meters/readings
  backup                      Snapshot the DB now into the configured backup folder
  purge-photos                Delete audit photos past 90 days
  ocr PHOTO                   Print reading OCR candidates and serial OCR/matching for debugging
  doctor                      Paths, counts, cost check and available tools
```

Environment: `LETOCONS_DATA_DIR`, `LETOCONS_CONFIG`, `LETOCONS_NO_NOTIFY=1` disables notifications (used in tests), `LETOCONS_THEME_DIR` overrides the Omarchy theme directory.

## Demo seed

| Meter | Registers | Demo readings |
|---|---|---|
| Casa Electricidad (`DEMO-LUZ-01`, digital) | Consumo | 15–21 Dec 2026: 12,000 → 12,080 kWh daily |
| Solar Bidireccional (`DEMO-SOL-02`, bidirectional) | Importación (consumo), Exportación | 15–21 Dec 2026: 5,000 → 5,061 kWh imported; 300 → 333 kWh exported |
| Agua Casa (`DEMO-AGUA-03`, mechanical) | Consumo | 15–21 Dec 2026: 120.500 → 122.010 m³ daily |
| Casa Analógico (`DEMO-ANA-04`, analog) | Consumo | none — manual entry |

## Development

```bash
cargo test -p letocons-core          # core unit + integration tests
cargo test                            # workspace tests
cargo build --release -p letocons     # release TUI binary
cargo build --release -p letocons-gui # release desktop GUI binary
cargo test -p letocons-gui            # GUI config test (unit tests)
cd android && JAVA_HOME=/opt/android-studio/jbr ./gradlew :app:testDebugUnitTest :app:assembleDebug
```

Layout:

```
crates/letocons-core/    Rust library: model, SQLite DB, tariff engine, analysis, braille charts,
                         import/export, bundle, seed, retention
crates/letocons-ocr/     Rust library: legacy TUI OCR (not used by letocons-gui on branch allia)
docs/OPENROUTER.md       Android OpenRouter free vision setup, links, limits and troubleshooting
crates/letocons-tui/     Rust binary: ratatui TUI (app state/forms, ui rendering, theme, config, CLI)
crates/letocons-gui/     Rust binary: native egui desktop app (dashboard, charts, history, photos, etc.)
android/                 Kotlin/Compose app (Store.kt, Logic.kt, MainActivity.kt, Widget.kt) + demo seed asset
contrib/systemd/         letocons-remind.service + .timer
contrib/desktop/         letocons.desktop launcher entry (letocons-gui)
contrib/hypr/            letocons.lua (window rule + binding)
scripts/install.sh       User installer
```

## Deferred for later

These are intentionally parked for a future release; they are not part of the current v0.2.x scope.

- **Google Play Store release**
  - Create the Play Console account and complete identity verification. A new personal account (created after 13 Nov 2023) must run a closed test with at least 12 testers opted in continuously for 14 days before applying for production; an organization account avoids that rule but needs D-U-N-S verification.
  - Build a signed Android App Bundle (`./gradlew :app:bundleRelease`) from the **sanitized public repo only**, never from the local full-data repo.
  - Choose Play App Signing strategy: enroll the existing release key as the app signing key (keeps GitHub/Obtainium installs update-compatible) and register a separate upload key, or let Google generate the app signing key (simpler, but Play and GitHub builds then have different signatures).
  - Privacy/store readiness: on branch `allia` ML Kit/OCR is no longer bundled; keep `INTERNET` for Gemini photo reading, review the Gemini data flow/privacy disclosure, and disable or restrict Android Auto Backup for the database, audit photos and Gemini key.
  - Store presence: 512×512 PNG app icon, 1024×500 feature graphic, phone screenshots, short/full descriptions, hosted privacy policy URL, Data Safety answers, content rating questionnaire, target audience and category.
  - Bump `versionCode` above the current release before the first Play upload.

- **Google Sheets sync / Google Sheet as a shared database**
  - Recommended model: keep local SQLite/JSON as the offline source of truth for OCR, audit photos and fast local use, then add two-way sync with a Google Sheet (`local-first + Sheet mirror/master`) rather than making every read/write depend on the network.
  - Access without running our own server: direct Google Sheets API with OAuth on desktop and Android (`drive.file` scope preferred), or a per-user Google Apps Script web app called over HTTPS.
  - Sheet schema: `Medidores`, `Registros`, `Lecturas` (long format with readable meter/register columns plus stable IDs), optional `Tarifas`/`Metas`/`Periodos`, and an optional generated `Resumen` tab in the wide `Date,<meter>,...` format.
  - Sync rules: stable UUIDs, `actualizado` timestamps, tombstones for deletions (never just clearing a cell), batched pull/push, last-write-wins conflict reporting, and backups before writes.
  - Start with a smaller milestone if desired: push/pull the current wide CSV view first, then add two-way editing of the full multi-tab schema.
  - Privacy: readings and serials would live in the user's Google account and be visible to anyone the sheet is shared with; photos remain local. Update privacy wording before shipping.

- **Existing future work** (see [Known limitations / next steps](#known-limitations--next-steps)): remote/Tailscale sync (`letocons serve` + systemd), Windows packaging, further Android parity, and shared Rust core via UniFFI.

## Known limitations / next steps

- **OCR is best-effort**, never authoritative: clear seven-segment LCDs can be read automatically; blurry/glared LCDs, mechanical water registers and analog dials often need manual input. Photos rotated by multiples of 90° are detected automatically (EXIF + rotation-aware OCR); arbitrary tilt/perspective still needs manual help. Confirmation is mandatory and first readings are never prefilled.
- **No live sync**: Android and desktop share data only through `.letocons.zip`. A local `letocons serve` API + Tailscale + systemd service is the planned next phase; the Rust core was kept separate for that.
- **Android parity**: tariff and billed-period editing, a photo crop UI and in-app registration editing are desktop-first in v1.
- **Rust core on Android** is currently not linked via UniFFI; the Android app reimplements the same formulas and bundle format in Kotlin (`Logic.kt`, `Store.kt`), checked by JVM tests plus the desktop round-trip. Shared Rust via UniFFI is the planned cleanup when the server phase lands.
- **Windows** is untested and not packaged (the TUI and egui GUI are expected to compile there with Rust, but no Windows build is produced yet).
- **GUI desktop frontend**: deferred; the core and braille renderer are reusable by an `egui`/`iced` frontend.
- Real camera OCR on a physical Android device was not exercised in the emulator tests (emulator smoke tests cover launch, seeding, navigation, quick-reading intent and bundle round-trip).

## License

MIT (see `LICENSE`).
