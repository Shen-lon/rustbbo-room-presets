# Building Tools for Rustbbo

By **-Shenlon**. Move a selection with a live preview, copy part or all of a room, or paste a saved layout with WIRED. Saves use G-Presets JSON.

## TODO

- [ ] Find out what causes the Builders' Club (BC) catalog to change and whether Building Tools can detect added, removed or updated items without opening every catalog page.

## Install

Version 1.2.2 uses the plugin API from [Rustbbo 1.1.7](https://github.com/michyaraque/rustbbo/commit/15526b93e9202a13b0f01126b284fc34ca297044). Close Rustbbo, place `building-tools.plugin` in its `plugins` folder, and enable **Building Tools** under **Installed** after reviewing its permissions. Type `:build` to open the toolbox.

If you already have Building Tools, replace only `building-tools.plugin`. Your saves and settings stay in place.

## Toolbox

- **Copy** saves a room or selection. **Duplicate tile** and **Duplicate area** open a temporary paste preview and preserve the name you were typing. For direct access, use `:dupetile` or `:dupearea`.
- **Paste** opens your saves and **From clipboard**. The **Settings** tab is available from Copy or Paste.
- **Move** and `:move` open **Multi-select**. Combine items, stacks or areas, then click a floor tile to preview. Use `:quickmove` for the one-selection shortcut.
- **Last copy** appears when you have a copy to paste. You can also use `:lastcopy`.

A quick move of one unblocked item without a stacker starts when you press **Move here**. Group moves and moves with a stacker ask for confirmation. **All tools** or `:build` reopens the toolbox without clearing a preview. While a confirmed job runs, the toolbox opens its progress view.


## Upgrading from Copy-Pasting

Close Rustbbo first. Move only `room-presets-ghost-test.plugin` out of the plugins folder so the two plugins won't compete for commands. Keep your original data and settings. Rustbbo uses the filename to find them.

- Put the new plugin and the optional `Copy-existing-saves.ps1` in that same plugins folder and run the script there once. It copies JSON saves and settings, skips existing files and leaves originals untouched.
- To do it manually, copy the JSON files in `room-presets-ghost-test.data` to `building-tools.data` and copy `room-presets-ghost-test.settings.json` as `building-tools.settings.json`. Keep any newer files.
- Reopen Rustbbo and check **Paste** for your saves. The BC catalog cache rebuilds on demand.

## Move

1. Type `:move` in a room you can edit. **Items** toggles single pieces, **Stack** toggles all furniture anchored on a tile, and **Area** takes two opposite corners. Combine selections up to 300 floor items. **Filter by class** lets you narrow the selection before or after picking items.
2. In **Items** mode, click an empty floor tile after selecting pieces to pin the destination immediately. To preview different destinations first, choose **Adjust position** and point at a tile. The group follows your pointer immediately. Click once to pin the preview, or use **Pin preview** in the window. **Pick destination** starts following the pointer again.
3. Click a raised **X** or **Y** button to adjust one axis. **Z** appears with **Use stacker**. Point, then click to pin the preview again. All controls share the preview height. If a button is over a wall or beyond the floor, use the sliders, number fields or keys below.
4. Check the preview. Translucent copies show where the move will land. Other people still see the originals. Purple tiles mark the starting positions. Red items stay in place and are excluded. Rustbbo displays up to 200 moving ghosts. Yellow marks the destinations of additional pieces. The preview prioritizes one square per item before filling the rest of large footprints.
5. Press **Move here** and confirm. The plugin moves one existing room ID at a time, waiting for confirmation before continuing. This preserves the IDs used by WIRED. Moving real furniture can activate room logic.

### Class filters

Choose **Pick to include** or **Pick to exclude**, then click a floor item. Its miniature appears under that button. Hover to see the class name or click the icon to remove that filter. An empty Include list allows all classes. Exclusions take priority.

**Edit names** lets you type comma-separated class names or prefixes. Matching ignores capitalization. For example, include `wf_*` and exclude `wf_trg_*` to select WIRED except triggers. **Show icons** returns to the miniatures. Prefixes stay visible as text because they cover multiple classes. A code like `chair_norja*4` shows that specific color variant. **Hide filter** keeps the filters active. **Clear filters** restores the original selection.

### Precise movement

- Type signed offsets in the X, Y and Z fields. X and Y use whole tiles. Z accepts two decimal places with either a point or a comma. Offsets are relative to the original selection.
- Left and right change X. Up and down change Y. With a stacker enabled, Page Up and Page Down or the + and - buttons change Z by 0.01. Leave the input field before using keyboard shortcuts. The arrow keys adjust the preview only.
- Rustbbo 1.1.7 provides floor tile positions for the pointer and identifies walls without giving their coordinates. The in-room Z control uses tile movement for coarse adjustments.

### Stacking

**Natural stacking** uses room heights, blocked-tile flags and rotated footprints. Enable the plugin before entering for the best predictions. Furniture shapes help estimate the next height as a stack moves. Dynamic states and hotel rules can still change the result. Without a stacker, **Flatten** keeps the first reachable landing height and marks pieces that would land at a different height red.

**Use stacker** selects a suitable existing stack tile you own or a club tile in your own room. **Pick stack tile** lets you change it. Keep the helper outside the group and destination. The plugin returns it after moving. Z adjusts the original heights as a group in steps of 0.01 on the side buttons. **Flatten** sets every piece to the lowest selected height plus Z. You can preview before selecting a helper.

**Escape** or `:abortmove` cancels a preview. Switching to Copy & Paste clears the preview too. Closing the window clears it after a short delay. Once confirmed, **Stop moving** finishes the current request and returns the stacker. Closing the window alone does not stop a confirmed move. If an item changes, fails to arrive or lands at an unexpected height, the plugin stops the remaining moves. Completed moves stay in place. Check the room and helper if interrupted.

## Copy

1. In a room you can edit, type `:copy`. **Save whole room** always creates a file, using the room ID if **Save name** is blank. Spaces become dashes and repeated filenames get a number.
2. For part of a room, choose **Select area** and click two opposite corners. For a single stack click the first tile and choose **Use just this tile**. Leave the name blank and press **Copy area** for a temporary copy. Enter a name and press **Save** to keep a JSON file.
3. Click **Paste last copy** or type `:lastcopy` to preview your latest copy, or **Copy JSON** to put it on the clipboard. Temporary copies stay in memory until another copy replaces them or the plugin shuts down.

Copies include floor furniture anchored inside the selection. Wall items are skipped. Area copies automatically record WIRED links to floor items outside the area by their original room IDs. A whole-room copy uses local IDs throughout.

## Paste

1. Type `:paste`. Choose a save by name or use **From clipboard**. After you copy something, the **Last copy** button appears next to **From clipboard**. A search field appears when there are more than five saves.
2. **Keep outside links** starts on. Turn it off before opening the save if you only want links within the copy, especially in a different room. The original file stays intact.
3. Click the starting tile, or enter X and Y and select **Preview here**. Up to 199 items appear as translucent ghosts at their saved heights, rotations and states. Larger layouts show a footprint. Use **Preview options** for opacity, outlines, flat previews and height labels.
4. Click another tile to reposition a simple preview. For triggers or an existing stack tile, follow the prompts directly in the room. Choose the trigger spot first if both are needed. **Drop a spare** automatically finds a clear, level spot for the whole stack tile, preferably beside the triggers. If no spot fits or the chosen spot becomes blocked, click a clear spot yourself. The trigger spot stays selected.
5. Check the preview and close any WIRED editors. **Paste here** starts placing items immediately. Variables and their add-ons go first. Triggers stay away from the rest of the layout until WIRED setup succeeds. Stopping leaves placed items in the room.

After a successful paste, choose **Paste again**, or turn on **Repeat paste** before placing to open the next preview automatically. Each copy needs its own destination and **Paste here** click. Stopped or skipped runs do not repeat. The plugin keeps the last prepared layout in memory while you stay in the room. It reuses the parsed JSON and WIRED plan when the contents and **Keep outside links** match. It assigns fresh inventory IDs, rechecks outside links and verifies each new destination. Larger layouts can take a few ticks to prepare.

### When furniture is missing

Select **Paste the preset anyway** to preview just the available pieces. Check the skipped counts, choose a location and click **Paste here**. Changing the furniture source checks the original save again. The file stays intact.

- Each piece keeps its saved coordinates. If you have only some copies of a class, the first copies in file order are used.
- A WIRED box with a missing target or variable is placed without that setting. Other valid settings still run. Triggers stay parked for review when any pieces or settings are skipped.
- If the temporary spare is missing, this paste uses natural stacking where possible. If the layout requires support, select an existing room tile. Your default stays the same.
- If no pieces are available, change the source or add furniture and select **Check again**. An incomplete inventory check needs to finish before you can paste.

### Files and outside links

The save list shows JSON files in `plugins/building-tools.data/`. The client reads this folder on startup. Reopen Rustbbo after adding files in Explorer, or use **From clipboard**. Rustbbo accepts plain filenames of up to 60 characters using letters without accents, digits, dots, underscores and dashes. Plugin storage allows 200 files and 8 MiB total, including the BC cache.

The optional `outside` field on a WIRED row records the room ID, original selection slots, furniture IDs and classes. The standard `items` and `secondItems` lists use only local IDs. Other G-Presets readers may ignore the extension. Building Tools checks the room, ID and class before placement and checks each outside link again before saving WIRED. It leaves external furniture in place and omits its snapshot poses. Area files contain the original IDs even if you turn outside links off during paste.

## Settings

During a paste, consecutive placements share one stack tile. It changes height in place or moves directly to the next position. The tile returns to its starting position and height at the end of the batch, including before WIRED configuration. Consecutive trigger releases share it again after setup. If you stop a paste, check the tile and any items already placed.

- **Furniture source** lets you use your inventory, Builders' Club (BC), or prefer one and fall back to the other. **Inventory only** skips BC entirely.
- **Drop a spare** is the default for new installations. Select a stack tile size from 1 × 1 to 8 × 8. The plugin borrows or places a spare from the chosen source and picks it up after use. If a spare is missing, choose a room tile or skip the tile just for this paste when the layout allows it.
- **Use a stack tile in the room** lets you select an existing tile of the chosen size. It returns to its starting position after use.
- **Don't use a stack tile** uses natural stacking. Some heights need a helper. With a helper, triggers share a square at one height. Otherwise each trigger needs a connected free square on the same level.

BC matches are cached per hotel for six hours. A missing item is cached for ten minutes only after a complete scan. Immediate repeats can reuse BC usage for up to 60 seconds, accounting for completed loans and incoming count updates. The hotel may still show its own BC warning. **Settings** > **Refresh BC catalog** clears saved offers for that hotel. The next BC check looks them up again.

## If a step fails

**Retry** repeats a recoverable step. **Skip** skips it once. **Always skip errors** also skips the current recoverable error and resets for the next job. Review the notices and the final skipped count.

- While copying, a skipped WIRED stays in the file without its settings.
- While pasting, a skipped placement has no confirmed ID. WIRED links depending on it cannot be saved. If a placement timed out, another identical placement at that spot is blocked to avoid matching a late reply.
- Skipping a paste step leaves the triggers parked for review. Stopping leaves placed items in the room.
- Changes to permissions, occupied staging areas, missing helpers and incomplete snapshot restoration can still pause or stop a job.

## Shortcuts

| Command | Action |
| --- | --- |
| `:build` | Open the toolbox |
| `:dupetile` | Click a stack to duplicate it |
| `:dupearea` | Pick two corners to duplicate an area |
| `:lastcopy` | Preview the most recent copy |
| `:move` | Open Multi-select |
| `:quickmove` | Preview a single item, stack or area after the first selection |
| `:abortmove` | Cancel a preview or stop moving |
| `:copy` | Open Copy |
| `:copyall` | Save the whole room |
| `:copyarea 4 3 8 6` | Copy an area to Last copy. A name in the Copy tab also saves a file |
| `:paste` | Browse saves |
| `:paste balcony 5 11` | Preview balcony.json at a chosen location |
| `:paste 5 11` | Choose coordinates for a save or move an open preview |
| `:ghoststyle 60 cyan` | Set opacity and outline. Also accepts `plain`, `off`, `on` or `reset` |

## Build and test

Use Rust with edition 2024 support. Cargo fetches the pinned SDK revision from GitHub.

```sh
rustup target add wasm32-unknown-unknown
cargo install --git https://github.com/michyaraque/rustbbo.git --rev 15526b93e9202a13b0f01126b284fc34ca297044 --locked cargo_plugin
cargo test --locked --lib
cargo fmt --all -- --check
cargo clippy --locked --lib --tests -- -D warnings
cargo plugin pack
```

The package is written to `dist/building-tools.plugin`. Tests use the SDK's simulated room. The included [Rustbbo license](LICENSE-rustbbo.txt) covers the upstream material.
