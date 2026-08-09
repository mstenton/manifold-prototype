# Request Protocol Migration

In progress: source freshness remains unspecified. Before a Provider sources data that can change quickly, the serving Integrator needs to declare how long a source answer may be reused.

In progress: partial source availability remains unspecified. A Provider combining several Integrators cannot yet return available items while separately reporting an unavailable source through one `SourceResponse` result.

Resolved for filesystem enumeration: `Provider::initialize` receives Core's
shareable `SourceAccess` route after Integrators are bound. A Provider that needs
construction-time data can start its own worker there, so source routing is not
paid on each search. This is also the construction-time shape for the repository
Provider.
