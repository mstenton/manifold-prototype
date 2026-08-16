# Deferred Player Sections

The music Provider has one MPD player and declares one static `MPD` section.

A second player would require sections to be declared from search results rather
than at load time, so each player could contribute its own section and promoted
transport. That mechanism is deliberately not built: `Provider::sections()` is
static and source-free, and adding item-bound or dynamic section declarations
for a hypothetical second player would pre-build unused machinery. This stop
follows the contextual transport work, after the earlier `Relation::Lazy`
teardown demonstrated the cost of anticipating a use case.
