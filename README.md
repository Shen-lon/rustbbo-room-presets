# Room Presets for Rustbbo

Export a room or rectangle to G-Presets JSON, preview a layout with ghost furniture and restore its WIRED settings. This project contains the plugin. The client and its SDK live in [Rustbbo](https://github.com/Shen-lon/rustbbo/tree/feat/ghost-altitude).

## Install

Use a client built with [the ghost handle API](https://github.com/Shen-lon/rustbbo/commit/e4785c8f13c1593170e48a326d6d221826c63a90). The original Rustbbo 1.1.6 release predates these calls. Put `room-presets-ghost-test.plugin` in the client's `plugins` directory. Enable **Room Presets Ghost Test** after reviewing its permissions. Keep other versions that register the same commands disabled.

Open **:presets** in a room you can edit. The plugin keeps files in the client's plugin storage under `room-presets-ghost-test.data`. Replacing the plugin file keeps that folder intact.

## Export

- **Export all** saves the room's floor furniture and WIRED configuration. All included selections use preset IDs.
- **Select area** lets you click two inclusive corners or select a single stack. A piece belongs to the area when its anchor is inside.
- **Save outside the range furnis by ID** is off by default. Turn it on for an area to keep WIRED selections pointing to existing floor furniture elsewhere in the same room. The option has no effect on **Export all**.

The optional `outside` field on a WIRED row records the room ID, original selection slots, furniture IDs and classes for external targets. Normal `items` and `secondItems` contain only preset IDs. This separation preserves selection order even when a room ID equals a preset ID. Use this plugin to restore outside links. Other G-Presets readers may ignore the extension.

External furniture stays in place. Its snapshot poses are omitted. The plugin checks room, ID and class before placement and checks the relevant selections again before each save. If a target is missing, restore the original or export again. Turn the option off before sharing a portable layout.

## Import

1. Select **Import preset** and choose a saved file or **Paste JSON**. Pick inventory, Builders' Club, or your preferred source order. **Inventory only** skips Builders' Club.
2. Click the starting square or enter X and Y. Fewer than 200 pieces get ghost previews at the saved heights and rotations. Larger layouts show a footprint.
3. If prompted, click **Choose an empty area** and select a level spot outside the layout and its snapshot positions. With **Drop a spare**, the same click reserves a nearby footprint for the chosen Magic Tile size. With **Choose in room**, use **Select Magic Tile** to identify the existing helper to move and return.
4. Review the coordinates and confirm **Start import**. Variables and their add-ons are configured first. Triggers stay isolated until every WIRED save succeeds. With a Magic Tile they share a single square at a fixed height. Natural stacking uses connected empty squares at the same floor height, one per trigger.

If a placement lands at the wrong height, the import pauses. Check the item before retrying. Stopping leaves placed furniture and any unreleased triggers in the room.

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
cargo install --git https://github.com/Shen-lon/rustbbo.git --rev e4785c8f13c1593170e48a326d6d221826c63a90 --locked cargo_plugin
cargo test --locked --lib
cargo fmt --all -- --check
cargo clippy --locked --lib --tests
cargo plugin pack
```

The package is written to `dist/room-presets-ghost-test.plugin`. Tests use the SDK's simulated room. The included [Rustbbo license](LICENSE-rustbbo.txt) covers the upstream material.
