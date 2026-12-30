# Browse local style packs

Resize the window and scroll to reach every local pack and the add tile.

## Sub-features

- Responsive columns, unobstructed rows and scroll reachability.

## How to get to it (user POV)

Choose Style → Polish mode and browse the local grid.

## Driving it with GPUI

Run `node scripts/cicd/lib/acceptance/verify-desktop.mjs gpui`. With four built-in packs, expect one column at 760 × 520, two at 1000 × 700 and three at 1240 × 740. The three Styles records in `gpui.json` include measured bounds. Wheel gestures must bring each tile centre into view.

## Gotchas

The fixture uses grid mode, a fixed font scale and a known pack set. Recheck the stacked layout separately when relevant. The test performs no import or activation.
