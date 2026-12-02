# SPEC 085 - House Numbering Python test -> Rust test map

Status: every "newly written" Rust test is UNVERIFIED (written, never compiled or run).
Purpose: let `modules/house_numbering/**` Python be retired once the retention CI is switched.
Python is NOT deleted by this lane.

Totals (92 Python test functions): already covered 44, newly written 47 (19 unit/pure + 28 ignored
PostGIS/HTTP), not portable 1.

Paths: `U` = `modules/house_numbering/rust/src`, `F` = `apps/api-rust/src/house_numbering/file_codec`,
`I` = `apps/api-rust/tests/house_numbering_integration`.

Run (not executed by this lane):
- Pure: `cargo test -p ovg-module-house-numbering` and `cargo test -p openvietgis-api-rust --lib` (file codec) and
  `cargo test -p openvietgis-api-rust --test house_numbering_route_inventory`.
- Integration (disposable migrated PostGIS only; env contract in `I/support.rs`):
  `cargo test -p openvietgis-api-rust --test house_numbering_integration -- --ignored --test-threads=1`.

Python `modules/house_numbering/tests/` (unit):

| Python test | Rust test | Status |
|---|---|---|
| test_address_batch::test_normalized_similar_fields_share_group | U/address_review.rs::batch_group_keys | existing |
| test_address_batch::test_different_source_code_cannot_share_group | U/address_review.rs::batch_group_keys | existing |
| test_address_batch::test_conflict_and_existing_decisions_cannot_batch | U/address_review.rs::batch_group_keys | existing |
| test_address_batch::test_missing_road_requires_exact_prefix | U/address_review.rs::batch_group_keys | existing |
| test_address_prefix::test_prefix_valid | U/prefix.rs::canonicalizes_valid_vietnamese_alley_prefixes, python_prefix_parametrized_cases | existing (exact Python list added) |
| test_address_prefix::test_prefix_invalid | U/prefix.rs::rejects_invalid_prefixes, python_prefix_parametrized_cases | existing (exact Python list added) |
| test_address_prefix::test_child_prefix_and_number | U/route_import.rs::child_prefix_and_number | newly written |
| test_address_prefix::test_opt_in_grouping_holds_aliases_and_rewrites_parent | U/route_import.rs::opt_in_grouping_holds_aliases_and_rewrites_parent | newly written |
| test_address_suggestions::test_missing_prefix_is_not_street_frontage | U/address_review.rs::missing_prefix_is_not_street_frontage | existing |
| test_address_suggestions::test_exact_child_is_ranked_above_staged_parent | U/address_review.rs::exact_child_is_ranked_above_staged_parent | existing |
| test_address_suggestions::test_wrong_road_is_conflict_even_when_close | U/address_review.rs::wrong_road_is_conflict_even_when_close | existing |
| test_address_suggestions::test_duplicate_or_draft_not_strong | U/address_review.rs::duplicate_or_draft_not_strong | existing |
| test_address_suggestions::test_distance_and_lock_prevent_prefill | U/address_review.rs::distance_and_lock_prevent_prefill | existing |
| test_batch_numbering::test_reserved_before_anchor_and_tied_chainage | U/planning.rs::reserved_before_anchor_and_tied_chainage | newly written |
| test_batch_numbering::test_existing_evidence_conflicting_sequence_is_reviewed | U/planning.rs::existing_evidence_conflicting_sequence_is_reviewed | newly written |
| test_building_assignment::test_address_beats_nearest_and_normalizes_vietnamese | U/assignment.rs::address_beats_nearest_and_normalizes_vietnamese | existing |
| test_building_assignment::test_missing_alley_is_not_equivalent_to_explicit_main_road | U/assignment.rs::missing_alley_is_not_equivalent_to_explicit_main_road | existing |
| test_building_assignment::test_duplicate_road_names_and_code_conflict_require_review | U/assignment.rs::duplicate_road_names_and_code_conflict_require_review | existing |
| test_building_assignment::test_geometry_only_not_high_confidence_and_locked_building_blocked | U/assignment.rs::geometry_only_not_high_confidence_and_locked_building_blocked | existing |
| test_building_assignment::test_deep_alley_prefix_keeps_hierarchy | U/assignment.rs::deep_alley_prefix_keeps_hierarchy | existing |
| test_hybrid_retention_contract::test_retained_house_numbering_routes_match_frozen_inventory | apps/api-rust/tests/house_numbering_route_inventory.rs::retained_house_numbering_routes_are_mounted_and_deny_anonymous_callers (+ spec066_route_inventory.rs::frozen_api_inventory_is_mounted_on_full_profile) | newly written. DIFF: Python handler names are not compared (Python-only concept). |
| test_numbering_audit::test_gap_is_only_information_and_reservations_count_as_occupied | U/planning.rs::audit_gap_is_only_information_and_reservations_count_as_occupied | newly written |
| test_numbering_audit::test_collision_and_wrong_parity_are_blocking | U/planning.rs::audit_collision_and_wrong_parity_are_blocking | newly written |
| test_numbering_audit::test_wrong_order_and_tied_chainage_are_blocking | U/planning.rs::audit_wrong_order_and_tied_chainage_are_blocking | newly written |
| test_numbering_audit::test_wrong_prefix_and_new_candidate_occupied_are_blocking | U/planning.rs::audit_wrong_prefix_and_new_candidate_occupied_are_blocking | newly written |
| test_numbering_audit::test_generated_values_are_counted_and_historical_number_is_untouched | U/planning.rs::audit_generated_values_are_counted_and_historical_number_is_untouched | newly written |
| test_numbering_audit::test_identical_full_address_is_duplicate_only_within_same_street_tree | U/planning.rs::audit_identical_full_address_is_duplicate_only_within_same_street_tree | newly written |
| test_numbering_audit::test_parity_uses_actual_geometry_not_just_outdated_stored_side | U/planning.rs::audit_parity_uses_actual_geometry_not_just_outdated_stored_side | newly written |
| test_proposal_packet::test_decision_pdf_is_explicitly_draft_and_bounded | F/packet_pdf.rs::decision_pdf_is_explicitly_draft_and_bounded | newly written |
| test_proposal_packet::test_register_contains_all_rows_and_valid_xlsx | F/register.rs::register_contains_all_rows_and_valid_xlsx | newly written |
| test_proposal_packet::test_plate_qr_requires_approval_and_valid_snapshot | F/packet_pdf/plates.rs::plate_pdf_requires_approval_and_a_valid_snapshot | newly written |
| test_proposal_packet::test_appendix_is_separate_and_printable | F/packet_pdf.rs::appendix_is_separate_and_printable | newly written |
| test_proposal_packet::test_qr_url_reaches_nginx_canonical_app_and_is_url_encoded | F/packet_pdf/plates.rs::qr_url_reaches_the_canonical_app_and_is_url_encoded | newly written |
| test_route_import::test_multilevel_out_of_order_and_local_prefix | U/route_import.rs::multilevel_out_of_order_and_local_prefix | existing |
| test_route_import::test_full_prefix_parent_and_duplicate_checks | U/route_import.rs::full_prefix_parent_and_duplicate_checks | existing |
| test_route_import::test_cycle_or_missing_parent_block | U/route_import.rs::cycle_or_missing_parent_block | existing |
| test_route_import::test_existing_parent_by_saved_code_and_idempotency | U/route_import.rs::existing_parent_by_saved_code_and_idempotency | existing |
| test_route_recovery::test_labels_keep_full_alphanumeric_prefix_and_immediate_parent | U/route_import.rs::labels_and_expected_parent | existing |
| test_route_recovery::test_duplicate_paths_block_both_candidates_and_children | U/route_import.rs::duplicate_paths_block_both_candidates_and_children | existing |
| test_route_recovery::test_partial_selection_requires_ancestors_and_blocks_error_rows | U/route_import.rs::partial_selection_requires_ancestors_and_blocks_error_rows | existing |
| test_route_recovery::test_survey_conflicts_and_existing_links_block_review | U/route_import.rs::survey_conflicts_and_existing_links_block_review | existing |
| test_route_topology::test_missing_ancestor_levels_are_distinct_and_aggregated | U/route_import.rs::missing_ancestor_levels_are_distinct_and_aggregated | existing |
| test_route_topology::test_explicit_merge_preserves_source_codes_and_disputed_parent | U/route_import.rs::explicit_merge_preserves_source_codes_and_disputed_parent | existing |
| test_verified_links::test_verified_current_is_ready | U/address_review.rs::link_statuses | existing |
| test_verified_links::test_other_address_never_linked | U/address_review.rs::link_statuses | existing |
| test_verified_links::test_existing_route_and_protected_number | U/address_review.rs::link_statuses | existing |
| test_verified_links::test_stale_evidence_and_mismatched_address | U/address_review.rs::link_statuses | existing |

Python `tests/modules/test_house_numbering_domain.py` (pure domain):

| Python test | Rust test | Status |
|---|---|---|
| test_gap_before_suffix | U/domain.rs::numbering_cases_match_python_oracle | existing |
| test_suffix_and_existing | U/domain.rs::numbering_cases_match_python_oracle | existing |
| test_suffix_dash | U/domain.rs::numbering_cases_match_python_oracle | existing |
| test_alley | U/domain.rs::numbering_cases_match_python_oracle | existing |
| test_parity_direction_bounds | U/domain.rs::numbering_cases_match_python_oracle | existing |
| test_reserved_and_other_side | U/domain.rs::numbering_cases_match_python_oracle | existing |
| test_ambiguous_geometry_and_invalid_input | U/domain.rs::numbering_cases_match_python_oracle | existing |
| test_nonmonotonic_route | U/domain.rs::numbering_cases_match_python_oracle | existing |
| test_shift_protects_locked_and_is_pure | none | not portable: `preview_shift` had no production caller and was removed in this lane (R2-05); restore from `git show 3d10cf34:modules/house_numbering/rust/src/domain.rs` and re-add the test if the owner wants the capability back |
| test_all_categories | U/domain.rs::reconciliation_all_categories_and_no_guess (+ classifies_reconciliation) | newly written |
| test_no_mutation_or_guess | U/domain.rs::reconciliation_all_categories_and_no_guess | newly written |
| test_transitions | U/domain.rs::proposal_transitions_require_reviewer_authority_and_reason | existing |
| test_authority_and_permission | U/domain.rs::proposal_transitions_require_reviewer_authority_and_reason | existing |
| test_oriented_measure | U/domain.rs::locates_orientation_and_matches_certificates_uniquely | existing |
| test_certificate_unique_matching | U/domain.rs::locates_orientation_and_matches_certificates_uniquely | existing |
| test_progress_and_import_accounting | U/domain.rs::progress_and_import_accounting | existing |
| test_safe_exports_and_certificate_gate | U/domain.rs::safe_exports_and_certificate_gate | existing |

Python integration (PostGIS + HTTP), all `#[ignore]`, written not run. Fixture is shared and not
recreated per test, so assertions are scoped to rows each test creates; each deviation is marked
`// DIFF:` in the Rust file. Rust test names below are in `I/<file>`.

| Python test (modules/house_numbering/tests/integration/) | Rust test | Status |
|---|---|---|
| test_house_numbering_runtime::test_house_numbering_us1_us3_real_postgis | runtime.rs::us1_register_and_activate_official_module, us1_inspect_preview_is_read_only_then_apply, us2_proposal_queue_packets_approval_and_recheck, us4_import_certificate_replays_safely_and_reconciles, us6_us7_offline_survey_replay_review_and_progress, us8_us9_official_document_download, us10_us11_search_private_household_and_public_export, module_disable_hides_routes_and_reenable_restores_them | newly written (progress asserted as lower bound: shared project) |
| test_house_numbering_us4_us5::test_house_numbering_us4_import_reconcile_and_us5_offline_progress | import_reconcile.rs::us4_csv_imports_replay_and_reconciliation_classes, us5_offline_survey_sync_review_conflict_and_progress | newly written (progress lower bound) |
| test_house_numbering_us4_us5::test_house_numbering_import_format_matrix | import_reconcile.rs::import_matrix_cp1258_csv, import_matrix_xlsx, import_matrix_shapefile_zip_requires_crs | newly written |
| test_house_numbering_us6_us7::test_house_numbering_us6_documents_and_us7_search_exports_privacy | documents_exports.rs::house_numbering_us6_documents_and_us7_search_exports_privacy | newly written (viewer grant not ported; Rust private-households returns 401 for service bearer, Python 403) |
| test_house_numbering_batch_100::test_document_batch_100_synthetic_buildings | batch_documents.rs::document_batch_100_synthetic_buildings | newly written |
| test_integration_address_lookup::test_approved_addresses_only_and_credential_scope | address_lookup.rs::approved_addresses_only_and_credential_scope | newly written |
| test_official_runtime_contract::test_official_runtime_contract_is_pinned | official_runtime.rs::official_runtime_contract_is_pinned | newly written (temporarily corrupts shared manifest capabilities and restores them) |
| test_survey_conflict_review::test_survey_conflict_breakdown_and_guard | survey_conflict_review.rs::survey_conflict_breakdown_and_guard | newly written (`building_updated` flag not returned by Rust PUT; dropped) |
| test_survey_signoff::test_signoff_requires_full_reconciliation_and_locks_points | survey_signoff.rs::signoff_requires_full_reconciliation_and_locks_points | newly written |
| test_route_tree_import::test_route_hierarchy_preview_apply_and_reimport | route_tree_import.rs::route_hierarchy_preview_apply_and_reimport | newly written |
| test_route_segments::test_grouped_segments_alpha_hierarchy_and_alias | route_segments.rs::grouped_segments_alpha_hierarchy_and_alias | newly written |
| test_route_recovery::test_review_parent_suggestions_and_partial_apply | route_recovery.rs::review_parent_suggestions_and_partial_apply | newly written |
| test_batch_numbering::test_batch_route_tree | batch_numbering.rs::batch_route_tree | newly written |
| test_building_assignment_api::test_assignment_prefers_address_over_nearest_and_never_overwrites | building_assignment.rs::assignment_prefers_address_over_nearest_and_never_overwrites | newly written |
| test_catalog_recovery::test_catalog_reviewed_alias_is_code_scoped_and_stale_safe | catalog_recovery.rs::catalog_reviewed_alias_is_code_scoped_and_stale_safe | newly written |
| test_cluster_correction::test_cluster_correction_protects_distance_source_and_stale_preview | cluster_correction.rs::cluster_correction_protects_distance_source_and_stale_preview | newly written |
| test_prefix_recovery::test_prefix_recovery | prefix_recovery.rs::prefix_recovery | newly written |
| test_route_topology_recovery::test_recovery_groups_and_missing_parent_using_existing_gis_geometry | route_topology_recovery.rs::recovery_groups_and_missing_parent_using_existing_gis_geometry | newly written |
| test_house_numbering_edge_acceptance::test_lifecycle_scope_and_land_asset_coexistence | edge_acceptance.rs::lifecycle_scope_and_land_asset_coexistence | newly written |
| test_house_numbering_edge_acceptance::test_geometry_preview_and_proposal_guards | edge_acceptance.rs::geometry_preview_and_proposal_guards | newly written |
| test_house_numbering_edge_acceptance::test_offline_batch_of_50_replays_and_conflicts | edge_acceptance.rs::offline_batch_of_50_replays_and_conflicts | newly written |
| test_house_numbering_edge_acceptance::test_gps_quality_and_delegated_submission | edge_acceptance.rs::gps_quality_and_delegated_submission | newly written |
| test_house_numbering_edge_acceptance::test_plaque_split_merge_history_and_role_revocation | edge_acceptance.rs::plaque_split_merge_history_and_role_revocation | newly written |
| test_house_numbering_edge_acceptance::test_registry_crud_revision_dependency_and_audit | edge_acceptance.rs::registry_crud_revision_dependency_and_audit | newly written |

Python `tests/modules/` (extension platform, reference modules):

| Python test | Rust test | Status |
|---|---|---|
| test_extension_portability::test_linked_house_record_history_disabled_portability_and_scope | I/extension_portability.rs::linked_house_record_history_disabled_portability_and_scope | newly written (second org emulated by the Outsider's own org) |
| test_extension_portability::test_land_asset_atomic_copy_explicit_transition_and_replay | I/extension_portability.rs::land_asset_atomic_copy_explicit_transition_and_replay | newly written |
| test_reference_modules::test_two_independent_reference_modules_validate_core_extension_model | I/reference_modules.rs::two_independent_reference_modules_validate_core_extension_model | newly written |

## Known risks for the first real run

- `I/support.rs` copies the API binary beside the test exe (`CARGO_BIN_EXE_openvietgis-api-rust`) because
  import/export/document routes re-exec the API binary (`field_snapshot::reader_executable`).
- Several tests create projects or an extra org through the API with the Owner/Outsider sessions; they assume
  those roles may do so in the fixture.
- Response field names were read from the Rust handlers, not observed at runtime.
- Rust-vs-Python behaviour differences found while porting (all marked `// DIFF:`): private-households 401 vs 403 for
  service bearer; `PUT addresses/{id}` returns only `{id, revision}`; `/extensions/official` omits entity schemas;
  preview creation returns 201 only.
