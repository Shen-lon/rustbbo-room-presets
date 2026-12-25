# Room Presets for Rustbbo

Export a room or rectangle to G-Presets JSON, preview a layout with ghost furniture and restore its WIRED settings. This project contains the plugin for [Rustbbo](https://github.com/michyaraque/rustbbo).

## Install

Room Presets 0.8.0 uses [Rustbbo's native ghost API](https://github.com/michyaraque/rustbbo/commit/62bd9874caf247c9085f28ce12df5cfe5bf189b8). Use [Rustbbo 1.1.7](https://github.com/michyaraque/rustbbo/commit/15526b93e9202a13b0f01126b284fc34ca297044) or a compatible newer version. The published 1.1.6 release predates this API. Keep the 0.7.0 plugin paired with the old experimental client.

Put `room-presets-ghost-test.plugin` in the client's `plugins` directory. Enable **Room Presets** after reviewing its permissions. Keep other versions that register the same commands disabled.

Open **:presets** in a room you can edit. The plugin keeps files in the client's plugin storage under `room-presets-ghost-test.data`. Replacing the plugin file keeps that folder intact.

## Export

- **Export all** saves the room's floor furniture and WIRED configuration. All included selections use preset IDs.
- **Select area** lets you click two inclusive corners or select a single stack. A piece belongs to the area when its anchor is inside.
- **Save outside the range furnis by ID** is off by default. Turn it on for an area to keep WIRED selections pointing to existing floor furniture elsewhere in the same room. The option has no effect on **Export all**.

The optional `outside` field on a WIRED row records the room ID, original selection slots, furniture IDs and classes for external targets. Normal `items` and `secondItems` contain only preset IDs. This separation preserves selection order even when a room ID equals a preset ID. Use this plugin to restore outside links. Other G-Presets readers may ignore the extension.

External furniture stays in place. Its snapshot poses are omitted. The plugin checks room, ID and class before placement and checks the relevant selections again before each save. If a target is missing, restore the original or export again. Turn the option off before sharing a portable layout.

## Import

1. Select **Import preset** and choose a saved file or **Paste JSON**. Pick inventory, Builders' Club, or your preferred source order. **Inventory only** skips Builders' Club.
2. Click the starting square or enter X and Y. Up to 199 pieces get local previews at their saved heights, rotations and states. Larger layouts show a footprint. The preview starts at 78% opacity with a cyan outline. Moving the pointer or changing the style updates each ghost in place. **Flat preview** uses the current stack height.
3. If prompted, click **Choose an empty area** and select a level spot outside the layout and its snapshot positions. With **Drop a spare**, the same click reserves a nearby footprint for the chosen Magic Tile size. With **Choose in room**, use **Select Magic Tile** to identify the existing helper to move and return.
4. Review the coordinates and confirm **Start import**. Variables and their add-ons are configured first. Triggers stay isolated until every WIRED save succeeds. With a Magic Tile they share a single square at a fixed height. Natural stacking uses connected empty squares at the same floor height, one per trigger.

## Handling errors

The progress panel offers **Retry** and **Skip** for recoverable errors. **Skip** advances one step. **Always skip errors** also skips the current error when selected and stays on for the rest of that import or export. Every new job starts with it off. Check the notices for individual errors and the final summary for the skipped count.

- During export, skipping an unreadable WIRED keeps the furniture and its preset ID in the JSON. Its configuration is omitted.
- During import, skipped placements and saves stay unconfirmed. WIRED selections that require a missing ID cannot be saved. If a placement timed out, a matching copy at the same location is blocked to prevent a late reply from linking the wrong furniture.
- Skipping any import step leaves triggers parked for review. Check the skipped items before moving triggers yourself. Stopping leaves placed items in the room.
- Room permissions, staging conflicts, missing helpers and incomplete snapshot restoration can still pause or stop a job. Fix the problem before retrying.

| Command | Action |
| --- | --- |
| `:presets` | Open the panel |
| `:exportall` | Save all floor furniture and WIRED |
| `:exportarea 4 3 8 6` | Export a rectangle using the current outside-link setting |
| `:importpreset stack.json 5 11` | Preview a saved file at a chosen location |
| `:heighttest` | Toggle three local copies above a piece of furniture |
| `:ghoststyle 60 cyan` | Set opacity and outline. Also accepts `plain`, `off`, `on` or `reset` |

## Build and test

Use Rust with edition 2024 support. Cargo fetches the pinned SDK revision from GitHub, so a separate client checkout is optional.

```sh
rustup target add wasm32-unknown-unknown
cargo install --git https://github.com/michyaraque/rustbbo.git --rev 15526b93e9202a13b0f01126b284fc34ca297044 --locked cargo_plugin
cargo test --locked --lib
cargo fmt --all -- --check
cargo clippy --locked --lib --tests
cargo plugin pack
```

The package is written to `dist/room-presets-ghost-test.plugin`. Tests use the SDK's simulated room. The included [Rustbbo license](LICENSE-rustbbo.txt) covers the upstream material.
