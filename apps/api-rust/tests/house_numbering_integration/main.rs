//! Ignored PostGIS/HTTP ports of modules/house_numbering/tests/integration/** and
//! tests/modules/**. UNVERIFIED: written, never run. See support.rs for the fixture contract.
#![cfg(feature = "house-numbering")]
mod support;

mod address_lookup;
mod assignment_completion;
mod assignment_outbox;
mod batch_documents;
mod batch_numbering;
mod building_assignment;
mod catalog_recovery;
mod cluster_correction;
mod documents_exports;
mod ecosystem_staging;
mod edge_acceptance;
mod extension_portability;
mod import_reconcile;
mod numbering_fixture;
mod official_runtime;
mod prefix_recovery;
mod reference_modules;
mod route_recovery;
mod route_segments;
mod route_topology_recovery;
mod route_tree_import;
mod runtime;
mod survey_conflict_review;
mod survey_signoff;
