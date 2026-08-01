> **Manifold — Foundation, §2.** Normative on boundaries. See [index](00-index.md) for the section map and the authority rule.

---

## 2. Vocabulary

| Term | Definition | Owner |
|---|---|---|
| **Layer** | One entry in the navigation stack. Has a source, a Selection View, a surface, and escape semantics. | Core |
| **Scope** | The domain a Layer is showing: its items, context, qualifiers, sections and panel. | Provider |
| **Section** | A grouping within a Selection View. Non-selectable. | Provider declares, Core assembles |
| **Composition** | Which surface regions exist for an invocation. | Core, config-selected |
| **Cursor** | Where the user is. Always exactly one card. | Core |
| **Selection** | What the user has marked. Zero or more cards. | Core |
| **Subject** | What an action targets: the Selection if non-empty, otherwise the Cursor's card. One or more items. | Core |
| **Card** | The single presentation form. Presents an Item, an Action, or a Control. | See §9 |
| **Entry** | The text input region. Nothing else is called an entry. | Core |
| **ItemId** | An item's stable id, unique within its provenance. What deduplication, usage records and subject binding key on. | Provider |
| **ActionId** | The id of an Action, distinct from an ItemId. What actions deduplicate by. | Adapter |
| **CardKey** | What a Cursor or Selection points at: §3.3's three selectable roles — Item, Action, and Control once implemented. | Core |

"Layer" also describes the architectural tiers in casual speech. Those are called **roles**; Layer is reserved for the navigation stack.
