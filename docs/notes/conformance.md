# §17 targets and the tests that stand for them

Written 2026-12-14. CLAUDE.md: a target is done when its test is green and
un-`ignore`d. This says which test that is, and where there is none. "Fixture"
means a Provider or Integrator of the test's own; it shows Core's behaviour and
not that the real program behaves so.

Run all of it with `cargo test --workspace --locked`.

## Stage one

| Target | Test | Gap |
|---|---|---|
| Copy four where one has vanished | `core/tests/recording.rs` `a_copy_of_four_with_one_gone_places_three_and_names_only_the_fourth` | none |
| Lua file in a worktree, four capabilities, deduplicated by id | parts: `a_file_inside_a_worktree_is_offered_the_repository_action` (recording), `a_directory_item_receives_bids_from_both_capabilities` (`core/src/tests.rs`) | **no test with four capabilities and a shared id** |
| Git action only after the worktree premise, bid on `path` | `a_file_inside_a_worktree_…`, `a_file_outside_any_worktree_…`, `several_cards_in_one_directory_resolve_the_premise_without_one_probe_per_card` | none (fixture git) |
| Copy destination through the selection arm, no Provider named | `activating_copy_pushes_a_pending_layer_listing_only_items_with_both_required_facets`; `core/tests/invocation_routing.rs`; role graph `manifold-cli/tests/role_dependencies.rs` | none |
| Delete confirmed, revalidated just before | `activating_delete_pushes_confirmation_without_deleting`, `core/tests/invocation.rs` `a_premise_that_changed_since_the_offer_stops_the_invocation_and_says_why`, `confirming_does_not_stand_in_for_the_check_before_invocation` | none |
| Same file by typing and by navigating | — (closest: `the_action_layers_subject_is_the_same_whichever_path_opened_it`, which compares two ways of opening actions) | **not covered** |
| Controls by typing; `:quit` dismisses | `colon_lists_the_sigil_addressable_control_and_a_partial_token_filters_it`, `tab_on_quit_completes_and_dismisses_in_one_press` | none |
| One line in the terminal, identical through stdin | `frontends/raw` row tests; `wiring/tests/choose.rs` | **no comparison of the two, none of trailing accessories** |
| First frame within budget | `scripts/budget` (measured, gated); `wiring/tests/latency.rs` | the shell Frontend is not measured |

## Stage two

| Target | Test | Gap |
|---|---|---|
| Panel survives a scope change | `core/src/tests.rs` `a_panel_lease_survives_a_layer_change_with_the_same_subscription`; `core/tests/music.rs` | none |
| Bound value without reflow, released when scrolled away | `a_bound_event_updates_every_matching_field_but_not_other_fields`, `visibility_leases_follow_the_viewport_without_rendering` | reflow is a Frontend matter and is not tested |
| Offered then withdrawn when MPD stops | `core/tests/playback.rs` `transport_is_routed_by_serves_and_rechecked_before_invocation` | fixture, not MPD |
| Unavailable action shows its reason | `core/tests/music.rs` `unreachable_library_actions_remain_offered_with_a_reason` | none |
| Transport promoted above the queue | `core/tests/playback.rs` `cursor_traverses_cards_in_their_section_render_order` | fixture; the shipped music surface binds keys instead (§11.2) |
| Play does not dismiss | `adapters/media` `declares_four_staying_transport_actions_…`, `library_actions_stay_and_play_is_default_only_for_tracks`; `core/src/tests.rs` `stay_never_exits` | none |
| Live queue re-runs, anchored, order unchanged | `a_live_rerun_keeps_existing_order_and_inserts_new_items_at_their_rank`, `a_live_rerun_reanchors_cursor_and_shrinks_selection` | fixture, not MPD |
| Two tracks: queue offered, transport withheld | `core/tests/music.rs` `two_selected_tracks_offer_library_actions_and_withhold_transport` | none |
| Three facets, no Provider carrying `path` | `providers/music` `no_music_item_claims_a_path` | none |

## Needs the real thing

A compositor (summon, focus, the shell drawing), a running MPD, the network
(`bin/*-worker/tests/live.rs`, `ignore`d). None of these runs in CI.
