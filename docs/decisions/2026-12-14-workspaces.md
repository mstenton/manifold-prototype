# Workspaces: a panel may picture several windows, and a relation may be volatile

Date: 2026-12-14 · Sections: §3, §9.4, §13.3 · Reverses: none; extends
[panel-window-view](2026-12-12-panel-window-view.md)

## Rule

`PanelVisual` has an optional `arrangement`: the size of an area and the windows
placed in it, each by the window system's own name. A Provider declares it
through `Presents::window_arrangement`. A Frontend that can show windows draws
them in their places, live, while the panel is up; the panel's fields say the
same in words (§10.4). As with `window`, names and places cross, never pixels.

A `RelationOffer` may be `volatile`. Core asks a volatile relation each time and
keeps no answer. Other relations are cached as before.

## Reason

A workspace is recognised by its layout, which one window's picture cannot show.

The daemon keeps its Cores, and a resolved relation outlives the session that
asked. That suits what a thing *is* (a folder's repository) and is wrong for
what is *on* a workspace, which changes while both Items stay the same.

## Consequences

- Capturing several windows costs more than one. It lasts only while the panel
  is open.
- The Provider of a volatile relation pays a source request per opening.

## Revisit

If a volatile relation is needed on cards in a list, where one request per card
per frame would not fit §1.2: relations would then need leases (§6.2).
