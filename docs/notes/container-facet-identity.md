# Container facet identity

Commit `88245ea` made the Files and music Providers register the same
`container` facet. Both declare `FacetContract::None`, so startup accepts the
second registration because there is no structural contract to compare. The
registry did not establish that a directory and a music grouping mean the same
thing.

The container Adapter bids Enter on any item carrying `container`. That a
directory, artist, album, and playlist are compatible instances of that shape
is currently a convention between the Providers and Adapter, with nothing in
the registry enforcing it.

This is the first concrete instance of the deferred question of whether facet
identity exists separately from its display text. No fix is made here: a
directory and an album are both genuinely enterable, so the convention is
currently correct. The finding is only that `FacetContract::None` cannot help
the registry distinguish incompatible meanings if one appears later.
