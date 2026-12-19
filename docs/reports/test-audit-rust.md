# Test audit, Rust: tests removed without losing coverage or mutant kills

The Rust half of the audit; the web half and the rule are in `test-audit.md`. A test goes only when every product line,
region and function it covers stays covered by a kept test, and every mutant it kills is still killed by a kept test.

## Result

| | Before | After |
|---|---|---|
| Tests (`cargo nextest`, whole workspace) | 4685 | 4319 |
| Test-run time (nextest, one machine, run back to back) | 132 s | 119 s |
| Covered product lines | 108767 | 108748 |
| Covered regions | 126361 | 126325 |
| Covered functions | 15876 | 15870 |

366 tests are removed: overlord 279, overlord-core 81, overlord-db 3,
overlord-node-proto 3. The suite is green (4319 passed, 7 skipped).

## How

1. **Per-test coverage.** Every test ran alone under llvm-cov at the audit's base (`79305a5a6`), recording the product
   lines it covers. A greedy pass found the tests whose every line another test also covers.
2. **Mutants.** cargo-mutants listed 28703 mutants. Only the mutants the removal candidates cover were run, 4328 of them,
   because removing a test can only change those:
   - 2554 were killed by a kept test, so their candidates are safe;
   - 383 did not compile, 5 timed out;
   - 55 survive every test (the list below);
   - 817 were not finished when the run was stopped, so every test that covers one of them is kept.
3. **Mutants a candidate killed alone.** Where the only killers were removal candidates, those candidates were kept
   (69 mutants).
4. **Rebase.** The set was rebuilt on main at `182da3fe4`: only tests that exist there with an unchanged body are
   removed. Nine candidates were edited on main, so they stay; eleven no longer exist.
5. **Kept by rule.** An independent judge pass over the 551 remaining candidates flagged 185 that guard
   something no mutant reaches. They stay: 80 pin a security boundary, 80 a wire or schema contract, 33 a repository gate
   (pins, digests, schema files, generated lists), 5 concurrency behaviour. This follows the rule `test-audit.md` states.
6. **After.** The suite, per-file coverage and clippy (`-D warnings`) were rerun on the final tree. Product lines,
   regions and functions were compared per file and function, with the line numbers mapped through the deleted code.

## Coverage

The totals above differ because deleting a test module removes its own lines from the count. Per file, no product line,
region or function is lost, except these, which only kept tests cover and which read differently from run to run
(spawned tasks that finish after a test returns):

- `lavish/adapter.rs:256`, `rpc/supervisor/child.rs:706`, `rpc/supervisor/mod.rs:777` and `:1906`, `watcher/run.rs:74`.
  Run alone, the five tests that cover them gave 0 to 2 hits on three runs. None of the removed tests covers them.

Not measured: branch coverage, which `cargo llvm-cov` does not report on stable Rust.

## Why each test went

Every removed test duplicates what a kept test covers and kills: the same function with a different input of the same
class, an assertion on a branch another test also drives, a second wire echo of a shape a round-trip test pins, a helper
checked beside the code that uses it. None sits in `crates/ecluse`, `crates/overlord/src/merge` or the reviewer pool.

## Surviving mutants that show real gaps

55 mutants of the scoped run survive every test, before and after. Files with the most:

- `footprint/scan.rs` (8): the batch parse arithmetic and the readability checks;
- `ci_main/body.rs` (6): the failing-run excerpt;
- `backup/naming.rs` (5): archive names;
- `node/node_vault/platform.rs` (3), `idleness/cases.rs` (the window edge, `>` vs `>=`), `plugins/grants.rs`
  (`Components::is_empty`), `secrets/mod.rs` (`command_value`, `||` vs `&&`), `rpc/watch.rs`
  (`decode_watch_cursor`).

No test was added for them.

## Not measured

- **Whole-workspace mutation baseline.** Each build of the mutated tree takes minutes; 28k mutants was infeasible.
  Only the mutants the candidates cover were run, and the 817 unfinished ones make the set
  smaller, never larger.
- **Per-test attribution of the unfinished mutants.** Their covering tests are all kept.

## The removed tests

- `overlord-core::call_markup::tests`: `cuts_at_the_first_marker_and_trims`; `drops_the_bracket_a_namespaced_marker_leaves`; `only_markup_cuts_to_nothing`; `prose_with_angle_brackets_has_no_marker`
- `overlord-core::clock::tests`: `a_zero_fake_sleep_resolves_at_once_and_a_dropped_one_is_not_counted`; `fake_clock_moves_only_when_advanced`; `fixed_clock_never_moves`; `system_clock_reads_the_epoch_and_never_goes_back`
- `overlord-core::compare::tests`: `orders_by_utf16_unit_as_ts_does`
- `overlord-core::conventional::tests`: `a_conventional_header_reads_its_type_scope_breaking_mark_and_description`; `conventional_subjects_are_required_on_the_listed_owners_repositories_only`; `no_listed_owner_means_no_conventional_subject_is_required`; `the_squash_subject_is_the_title_with_its_pull_request_reference_once`
- `overlord-core::env::tests`: `home_is_home`; `unset_and_empty_are_both_absent`
- `overlord-core::errors::tests`: `exit_codes_follow_the_refusal_kind`
- `overlord-core::exec::tests`: `fake_exec_answers_the_first_matching_rule_and_records_every_call`
- `overlord-core::guard::argv::tests`: `gh_command_args_puts_the_path_first`; `option_at_reads_glued_and_separate_values`; `option_value_reads_both_spellings`; `positionals_skip_options_and_their_values`; `stands_alone_never_reads_a_flag_s_value_as_a_flag`
- `overlord-core::guard::path::tests`: `basename_drops_trailing_slashes`; `resolves_lexically_as_node_does`; `tilde_is_the_home_directory_only_when_it_leads`
- `overlord-core::guard::rules::context::tests`: `a_url_stays_a_url`; `reads_an_assignment_as_ts_does`
- `overlord-core::guard::rules::dispatch::tests`: `tells_a_set_option`
- `overlord-core::guard::rules::git::tests`: `reads_a_push`; `reads_force_and_prune_as_a_force`; `tells_a_remote_write`
- `overlord-core::guard::rules::http::tests`: `reads_an_endpoint_as_its_api_path`
- `overlord-core::guard::rules::programs::tests`: `a_wrapper_runs_the_command_after_its_own_words`; `kills_by_a_long_option_and_spares_a_named_pid`; `reads_the_text_a_command_runs`
- `overlord-core::guard::rules::tools::tests`: `reads_a_tool_s_operands_past_a_double_dash`
- `overlord-core::guard::told::tests`: `names_the_first_main_only_verb`
- `overlord-core::http::tests`: `only_get_and_head_are_safe`
- `overlord-core::http::tests::client`: `a_handler_slower_than_the_timeout_is_a_transport_failure_saying_so`; `bytes_go_and_come_back_unchanged_whatever_they_hold`; `retry_after_is_the_first_lower_cased_retry_after_header`
- `overlord-core::ids::tests`: `is_base64url_shortest_form_no_padding`; `pads_to_the_slot_and_never_cuts`
- `overlord-core::jobs::tests`: `the_supervisor_is_the_job`
- `overlord-core::json::tests`: `nests_with_two_spaces_and_keeps_empties_short`; `slices_in_utf16_units_keeping_a_pair_whole`; `trims_js_whitespace`
- `overlord-core::physical_path::tests`: `resolves_links_and_keeps_a_missing_tail`
- `overlord-core::processes::load::tests`: `segments_drop_an_appending_assignment_as_the_guard_does`
- `overlord-core::prompt_doc::tests`: `only_a_line_opening_a_rule_or_example_tag_is_a_tag_line`
- `overlord-core::prompt_layer::tests`: `a_place_reads_back_from_its_column`; `a_prose_part_reads_the_workspace_text_when_it_has_one`; `a_rule_flag_set_to_always_reads_the_rule_always`; `a_stranded_rule_with_no_place_left_is_read_last`; `placed_rules_sharing_an_anchor_read_by_id_and_a_lost_anchor_reads_last`; `tail_start_is_the_end_run_of_workspace_rules_in_id_order_after_the_kept_ones`
- `overlord-core::redact::tests`: `cuts_at_300_utf16_units`
- `overlord-core::template::tests`: `a_raw_block_stays_as_written`; `an_unknown_filter_an_include_and_a_broken_tag_refuse`; `an_unknown_variable_refuses_in_output_and_in_a_condition`; `braces_that_are_no_template_are_text`; `known_placeholders_reads_only_names_outside_raw_and_none_when_it_does_not_parse`; `placeholders_and_flags_render`; `whitespace_control_comments_and_the_trailing_newline`
- `overlord-core::tests::github`: `a_read_the_active_account_makes_runs_once_without_asking_who_else_is_signed_in`; `is_none_for_a_branch_with_no_pull_request`; `origin_repo_of_names_the_origins_repository_as_spelled`
- `overlord-core::tests::placement`: `a_stored_long_task_threshold_moves_rule_3`; `the_default_policy_is_over_one_hour_and_five_gib_free`; `the_refusal_names_the_node_and_says_it_is_never_moved`
- `overlord-core::tests::ticket_history`: `a_headline_keeps_its_first_characters_and_says_it_was_cut`; `a_note_is_its_first_paragraph_with_the_whole_text_in_the_detail`; `a_verdict_names_its_pull_request_and_keeps_the_note`; `a_wait_says_what_it_waits_on_and_its_release_says_what_answered_it`
- `overlord-core::time::tests`: `hhmm_is_the_paris_wall_clock`
- `overlord-core::version::tests`: `install_dir_defaults_under_home_local_share_overlord_current`; `install_dir_overlord_install_dir_wins`; `install_dir_under_overlord_root_when_the_job_names_one`; `read_pin_says_which_file_is_missing_rather_than_guessing`; `the_agent_dir_is_the_variable_else_under_the_root`; `version_file_follows_overlord_version_file`
- `overlord-db::tests::migrate`: `migration_11_drops_main_do_skill_and_the_waiting_prompts_skill`; `migration_6_backfills_state_ts_from_the_journal`; `migration_8_gives_the_open_main_pins_a_day`
- `overlord-node-proto::tests`: `a_digest_is_64_lowercase_hex_digits`; `a_digest_s_bytes_write_as_its_hex`
- `overlord-node-proto::vault::tests`: `grant_items_keeps_each_item_once_in_its_first_order`
- `overlord::api::extract::tests`: `a_repeated_query_key_reads_as_its_first_value`
- `overlord::api::files::tests`: `climbs_stop_at_the_root`; `extname_is_nodes`
- `overlord::api::reads::tests`: `a_session_s_pid_is_its_running_child_s_and_none_once_the_child_is_gone`
- `overlord::api::routes::commands::tests`: `a_folder_with_a_slash_lists_its_own_entries`; `a_selector_without_a_provider_is_refused`; `a_whole_selector_wins_over_a_picked_row_and_carries_its_thinking`; `a_word_matches_folders_and_extensionless_files`; `folders_are_listed_beside_files_each_once`; `no_query_lists_the_home_s_own_entries_folders_first`
- `overlord::api::routes::titles::tests`: `a_form_reads_as_its_words`
- `overlord::api::stream::tests`: `a_print_follows_the_answer_and_its_failure`; `a_stream_is_sent_the_hosts_topics_then_its_workspaces_only`; `a_tick_that_unwinds_lets_the_next_stream_start_it_again`; `a_topics_first_print_is_its_baseline_and_only_a_new_print_is_a_change`
- `overlord::api::system_prompt::tests`: `a_state_without_a_system_prompt_is_refused`; `another_append_file_and_another_server_keep_omp_s_kinds`
- `overlord::approvals::tests`: `a_token_is_the_default_hand`
- `overlord::atomic_file::tests`: `a_failed_rename_leaves_the_target_untouched_and_removes_the_temporary_file`
- `overlord::bind::tests`: `overlord_url_has_no_trailing_slash_for_the_mcp_entry_appends_a_path`
- `overlord::catalog::tests`: `a_suffix_is_an_exact_level_auto_inherit_or_a_unique_prefix`; `omniroute_is_stripped_and_the_selector_trimmed`
- `overlord::chantiers::tests`: `a_percent_is_read_only_at_the_end_of_a_doing_step`; `a_step_is_found_under_its_own_title_only`; `a_step_that_left_the_file_meanwhile_is_refused_and_nothing_is_written`; `lists_the_open_steps_grouped_by_title_with_state_and_percent`; `only_the_undated_done_lines_written_since_the_last_round_get_todays_date`; `the_done_file_gets_the_step_under_its_title_newest_first`; `the_last_line_without_a_newline_is_ticked_too`; `ticking_removes_one_line_and_keeps_every_other_byte`
- `overlord::ci_main::actions::tests`: `failed_conclusions_are_the_ones_a_rerun_answers`
- `overlord::ci_main::body::tests`: `a_fence_in_the_log_cannot_close_the_excerpt_block`; `a_log_that_says_no_failure_keeps_its_last_lines`; `no_green_commit_and_no_flaky_commit_are_said_so`; `the_body_names_the_failing_workflow_the_merges_and_the_flaky_commits`; `the_excerpt_is_without_colours`
- `overlord::ci_main::decide::tests`: `a_failure_already_acted_on_is_left_alone`; `a_head_is_stale_once_and_never_when_its_date_is_unknown`; `a_head_with_any_check_is_never_stale_even_pending_for_hours`; `a_head_with_no_check_is_stale_the_second_its_own_window_ends`; `a_red_head_is_restarted_once_before_it_is_called_red`; `a_same_run_verdict_before_the_restart_s_pending_round_is_still_the_first_attempt_s`; `green_is_green`; `green_on_the_restart_is_flaky_once`; `no_check_on_the_head_or_one_still_running_waits`; `without_named_attempts_the_same_run_s_verdict_is_the_restart_s`
- `overlord::ci_main::github::tests`: `the_run_is_the_red_checks_when_any_is_red_else_the_newest`; `the_verdict_is_running_while_any_check_is_pending_then_red_if_any_is_red`
- `overlord::ci_main::state::tests`: `a_stale_notice_is_told_once_and_survives_a_restart`; `what_was_done_survives_a_restart`
- `overlord::cli::access::tests`: `vigie_s_user_class_and_its_former_name_loup_are_the_user_s`
- `overlord::cli::api::tests`: `body_of_reads_json_else_text`; `routed_puts_a_bare_path_under_api_with_the_project`
- `overlord::cli::config::tests`: `strip_one_newline_removes_a_crlf_or_lf_and_only_one`
- `overlord::cli::lavish::tests`: `a_publish_no_page_showed_prints_the_link_for_the_user`; `help_is_asked_of_the_command_before_it_or_of_lavish`; `what_overlord_replaces_is_refused`
- `overlord::clip::tests`: `clip_counts_its_own_unit`; `one_line_collapses_every_whitespace_run`
- `overlord::config::tests`: `the_guard_merge_and_session_rows_are_the_users_and_timings_are_not`
- `overlord::daemon::events::tests`: `a_burst_of_events_is_one_take_holding_every_pass_it_made_due`; `a_turn_end_makes_its_passes_and_the_supervisor_due_and_nothing_else`
- `overlord::daemon::fds::tests`: `crowded_from_eighty_percent_of_the_limit_and_never_without_one`
- `overlord::digest::tests`: `hex_writes_two_lowercase_digits_per_byte`; `random_bytes_have_the_length_asked`; `sha256_hex_is_the_known_digest_in_hex`
- `overlord::footprint::ranked_for::tests`: `the_git_lookup_runs_without_holding_the_roots_lock`
- `overlord::footprint::scan::tests`: `fingerprint_is_stable_on_the_same_files_and_moves_with_a_blob`; `parse_listing_caps_the_listing_and_counts_what_it_dropped`
- `overlord::github_app::daemon::tests`: `no_app_registered_runs_every_call_as_a_gh_account`
- `overlord::github_app::tests`: `a_key_is_read_from_the_pkcs1_pem_github_gives_and_from_pkcs8`; `a_repository_is_owner_slash_name`; `the_app_source_without_a_registered_app_says_how_to_register_it`
- `overlord::github_broker::tests`: `a_repo_is_owner_slash_name_in_githubs_characters`; `the_account_source_gives_the_accounts_own_token`
- `overlord::idleness::cases::tests`: `a_datetime_needs_an_offset_or_a_zone`; `an_unknown_case_is_refused_listing_the_built_in_ones`
- `overlord::idleness::engine::tests`: `a_weekly_window_held_over_a_weekend_opens_on_monday_and_names_its_closing`
- `overlord::idleness::eval::tests`: `a_wrong_tool_or_case_names_what_it_called`
- `overlord::idleness::gate::tests`: `a_merged_ticket_is_done_before_it_is_declared`; `any_record_is_a_declared_stop_even_inside_the_grace`; `nothing_declared_waits_out_the_grace_then_is_undeclared`; `working_is_busy_whatever_is_declared`
- `overlord::idleness::ladder::tests`: `a_pattern_matches_the_whole_id_not_a_part`; `no_match_or_no_pattern_gives_none`; `the_first_pattern_that_matches_anything_wins`
- `overlord::idleness::readers::tests`: `a_commit_with_an_unfinished_check_run_is_pending`
- `overlord::idleness::review::tests`: `a_fresh_reviewer_is_fine_a_stale_one_is_nudged_then_broken`
- `overlord::jobs::poll::tests`: `returns_none_at_the_deadline`; `returns_the_third_read_after_two_intervals_with_no_real_wait`; `runs_once_for_timeout_zero_and_stops_when_told`; `sleeps_only_what_is_left_of_the_timeout`
- `overlord::lavish::adapter::tests`: `the_sdk_tag_moved_is_the_injected_one_not_one_the_author_wrote_earlier`
- `overlord::lavish::shows::tests`: `a_publish_with_no_page_of_its_workspace_open_says_nobody_heard`
- `overlord::lavish::store::tests`: `base32_writes_five_bytes_as_eight_lowercase_characters`
- `overlord::lavish::waiting::tests`: `a_missing_or_unreadable_state_file_leaves_every_open_page_waiting`
- `overlord::lavish::wrapper::tests`: `every_refusal_says_what_to_do_instead`; `the_block_goes_before_lavishs_output_under_a_rule_line`
- `overlord::mcp_auth::config::tests`: `the_legacy_token_header_is_taken_out_and_a_persons_authorization_stays`
- `overlord::mcp_auth::pass::tests`: `many_expired_logins_keep_a_short_title_and_every_name_in_the_body`; `the_note_names_each_server_capitalised_and_is_read_back_by_its_names`
- `overlord::memory::local_model::tests`: `a_loaded_model_is_kept_and_reused`
- `overlord::memory::query::tests`: `a_query_of_stopwords_or_punctuation_is_none`; `rrf_of_one_empty_list_is_the_other_in_order`; `rrf_rewards_ids_both_lists_rank_and_keeps_ids_only_one_holds`
- `overlord::memory::recall::tests`: `a_dispatch_never_carries_its_own_tickets_brief`
- `overlord::mesh::tests`: `the_recording_irc_keeps_each_notice_and_fails_the_scripted_ones`
- `overlord::model::tests`: `a_failed_omp_is_the_last_line_it_said_else_how_it_exited`
- `overlord::model::thinking::tests`: `a_suffix_is_a_name_auto_or_a_unique_prefix`
- `overlord::node::approval::tests`: `a_command_s_digest_is_its_bytes_sha256`
- `overlord::node::channel::tests`: `dropping_the_sealed_end_closes_the_raw_connection`
- `overlord::node::lease::tests`: `the_node_refuses_an_op_older_than_one_it_took_whatever_the_op`
- `overlord::node::link::tests`: `taking_a_seq_is_once_and_the_frames_held_ahead_never_pass_the_cap`
- `overlord::node::node_vault::tests`: `the_approval_names_each_provider_as_its_maker_writes_it`
- `overlord::node::replica::tests`: `a_bundle_is_written_only_for_a_repository_with_a_commit`
- `overlord::node::tail::tests`: `a_file_longer_than_a_piece_goes_in_pieces_each_at_its_offset`; `a_file_not_written_yet_sends_nothing_until_it_is_and_a_forgotten_tail_nothing_at_all`; `a_tail_sends_the_file_from_the_central_s_length_then_only_what_it_grew_by`
- `overlord::node::transcript::tests`: `a_changed_byte_changes_the_digest`; `a_session_file_brings_its_subagent_transcripts_and_spills`
- `overlord::node::transfer::tests`: `a_read_of_a_file_this_holder_does_not_hold_answers_why`
- `overlord::notice::tests`: `a_refused_notice_errs_with_the_refusal_and_records_nothing`; `a_told_notice_is_recorded_with_its_session`; `text_with_a_body_puts_it_after_a_blank_line`; `text_without_a_body_ends_at_the_from_line`
- `overlord::orchestrator::keep::tests`: `a_failed_spawn_backs_off_for_exactly_its_backoff`; `a_pane_is_dead_only_when_gone_twice_in_a_row`
- `overlord::plugins::github::tests`: `a_missing_scope_is_upstream_with_its_typed_reason_and_the_tokens_scopes`
- `overlord::processes::files::tests`: `a_heartbeat_reads_back`; `a_missing_directory_lists_nothing`; `a_side_file_without_its_request_is_an_orphan`; `queueing_checks_enabled_and_freshness`
- `overlord::processes::host::tests`: `on_a_14_core_48_gib_mac_idle_sessions_no_longer_hold_the_pool_to_one_heavy`
- `overlord::processes::load::tests`: `a_ranked_recipe_name_wins_over_its_launcher`; `a_relative_wrapper_matches_its_basename`; `a_word_naming_an_object_member_is_no_launcher`; `an_unlisted_launcher_is_medium_and_so_is_nothing`; `npx_and_bunx_are_classed_by_the_package_they_run`; `two_ranks_of_one_load_in_one_segment_the_first_in_the_list`
- `overlord::processes::pool::tests`: `a_build_admitted_now_counts_in_full_until_the_measure_shows_it`; `a_busy_mac_leaves_less_room_than_declared_loads_say`; `a_running_build_is_counted_once`; `unmeasured_the_pool_counts_declared_loads_only`
- `overlord::profile::tests`: `only_the_worker_delivers_and_both_ticket_sessions_hold_tickets`; `standing_profiles_and_marks`
- `overlord::prompts::tests`: `a_ruled_prompts_override_that_toml_cannot_read_is_refused_with_its_line`; `a_value_that_looks_like_a_placeholder_is_written_as_it_is_never_expanded`
- `overlord::rpc::agent_commands::tests`: `summarizing_is_a_compact_and_a_tree_navigation_that_summarizes_nothing_else`
- `overlord::rpc::backend::tests`: `a_stream_yields_its_frames_and_dropping_it_is_the_unwatch`
- `overlord::rpc::busy::tests`: `a_host_that_does_not_answer_is_unknown_and_no_session`
- `overlord::rpc::fake::tests`: `a_host_that_is_down_answers_every_op_unavailable`
- `overlord::rpc::frames::tests`: `a_chunk_before_the_negotiation_is_refused`
- `overlord::rpc::supervisor::lines::tests`: `a_last_line_without_newline_is_a_line`; `an_overlong_line_is_skipped_and_the_stream_continues`; `invalid_utf8_is_replaced`
- `overlord::rpc::supervisor::process::tests`: `a_launch_layers_the_spec_then_omp_over_the_base_environment_and_drops_omps_unset_ones`
- `overlord::rpc::supervisor::tmpdir::tests`: `a_start_reaps_old_entries_no_kept_session_owns_and_leaves_fresh_ones`
- `overlord::rpc::watch::tests`: `keeps_the_deltas_of_the_message_streaming_now_for_a_watcher_joining_mid_turn`; `refuses_a_resume_past_its_last_event`
- `overlord::secrets::age::tests`: `a_fresh_install_without_a_key_seals_to_no_one_and_says_how_to_get_one`; `a_key_pair_seals_and_opens_and_names_its_recipient`; `a_line_that_looks_like_an_identity_and_is_none_leaves_the_file_empty`; `an_install_that_set_its_recipient_keeps_it_whatever_its_key_file_holds`; `an_unset_recipient_is_the_first_identity_of_the_users_own_key_file`
- `overlord::session_access::tests`: `a_running_child_runs_the_saved_access_only_when_its_overlay_holds_the_saved_text`; `an_empty_setting_filters_nothing_and_a_denial_of_everything_keeps_the_verbs`
- `overlord::session_files::cursor::tests`: `a_first_read_whose_window_opens_inside_a_long_line_starts_after_that_line_not_at_the_files_end`; `reads_a_long_sessions_recent_window_first_with_its_true_line_numbers`; `reads_only_what_was_appended_since_the_cursor_and_never_a_half_written_line`
- `overlord::session_files::entry::tests`: `tail_lines_drops_the_first_fragment_of_a_mid_file_read_and_keeps_the_last_400`
- `overlord::session_files::tools::tests`: `working_since_starts_after_the_last_ended_turn`
- `overlord::session_host::tests`: `a_node_not_heard_from_since_the_central_started_reads_offline_with_no_load`
- `overlord::shell::tests`: `quote_keeps_every_character_literal_even_a_single_quote`
- `overlord::skill_sources::tests`: `the_catalog_keeps_marketplace_and_cross_agent_skills_only`
- `overlord::store::task_links::tests`: `a_marker_is_a_line_naming_the_slug`; `a_pull_request_stacked_on_a_held_one_that_is_no_longer_open_is_the_tickets`; `a_pull_request_stacked_on_a_tickets_branch_is_the_tickets_at_any_depth`
- `overlord::swarm::fallback::tests`: `a_move_on_a_ticket_tells_the_session_to_go_on_with_it_and_the_main_session_how_back`
- `overlord::swarm::hung::tests`: `recover_when_moving_past_the_stall_window_or_idle_after_new_work`; `relaunch_a_working_hang_with_no_episode_and_ignore_one_not_working`; `tell_once_a_hang_after_the_relaunch_or_its_failure`
- `overlord::swarm::names::tests`: `random_hex_draws_two_hex_characters_per_byte_and_a_fresh_value_each_time`
- `overlord::swarm::parts::tests`: `a_template_places_the_peers_text_only_through_its_placeholder`
- `overlord::swarm::pr_set::tests`: `a_worktree_git_cannot_read_names_no_branch`
- `overlord::swarm::repo::tests`: `the_workspace_directory_is_its_own_unless_recorded_and_a_gone_one_refuses`
- `overlord::swarm::rules::tests`: `a_diff_sorts_each_id_into_changed_added_and_removed`; `a_map_numbers_an_id_met_again_where_spans_refuse_it`; `replace_swaps_one_body_and_keeps_the_rest`; `spans_read_each_rules_id_and_body`; `the_version_line_is_no_rule`
- `overlord::swarm::stack::tests`: `a_prompt_file_is_the_fixed_section_then_each_part_the_brief_in_place_of_the_roles_own`
- `overlord::swarm::worktree::tests`: `a_repository_s_lock_entry_lives_while_a_handle_does_and_handles_share_one_lock`; `inside_is_true_for_the_root_and_below_false_for_a_sibling`
- `overlord::tests::api_auth`: `evicts_the_oldest_bucket_instead_of_growing_without_a_bound`
- `overlord::tests::api_events`: `a_cursor_round_trips_an_entry_id_with_a_colon_included`; `a_resume_of_a_session_that_ended_is_refused_before_any_stream_opens`
- `overlord::tests::api_session_reads`: `fill_puts_the_session_for_id_and_a_placeholder_for_the_rest`
- `overlord::tests::api_stream`: `a_framed_artifact_stays_watched_for_two_minutes_then_drops`
- `overlord::tests::backup`: `an_unset_backup_target_refuses_naming_the_setting_and_shows_as_none`; `keeps_the_newest_hourlies_then_the_newest_of_each_day`; `never_prunes_the_mac_era_archives`; `removes_nothing_when_nothing_is_pruned`; `the_handler_table_names_backup_run`
- `overlord::tests::config_settings`: `a_changed_row_is_one_whose_value_is_no_longer_its_default_and_a_secret_never_is`; `is_dropped_setting_names_the_rows_the_imports_skip`
- `overlord::tests::cron_trigger`: `a_day_that_never_happens_in_its_months_has_no_fire_time`; `a_fixed_time_fires_at_three_on_the_spring_forward_day_and_once_on_the_fall_back_day`; `an_interval_fires_on_both_passes_of_the_repeated_hour`; `day_of_month_and_day_of_week_both_hold`; `format_paris_iso_on_both_sides_of_each_transition`; `last_days_nth_weekdays_and_names`; `schedule_union_in_paris_time`
- `overlord::tests::daemon`: `a_loop_that_dies_before_the_stop_ends_the_daemon_with_an_error_naming_it`
- `overlord::tests::date_parse`: `utc_day_is_the_utc_calendar_day`; `utc_iso_carries_a_fraction_that_rounds_to_the_next_second`
- `overlord::tests::doctor_host`: `a_runtime_program_the_host_lacks_is_named_with_the_feature_that_needs_it`; `find_program_looks_in_the_runtime_bin_then_on_path_and_takes_an_absolute_path_as_it_is`
- `overlord::tests::guard_session`: `a_session_state_round_trips_through_json`; `the_state_dir_is_the_variable_else_the_live_dir`
- `overlord::tests::hindsight::bank`: `names_a_bank_from_the_key_never_the_keys_slashes`
- `overlord::tests::host_alerts`: `keys_are_short_plain_names`
- `overlord::tests::mcp`: `the_config_lives_in_overlords_agent_dir_never_elsewhere`
- `overlord::tests::merge_slots`: `live_attached_sql_lists_the_live_states_but_ordered`
- `overlord::tests::mimic_config`: `normalize_url_keeps_http_and_https_addresses_and_drops_the_trailing_slash`
- `overlord::tests::mimic_gateway`: `not_configured_names_the_missing_row`
- `overlord::tests::mimic_sync`: `nothing_is_written_while_mimic_is_not_configured`
- `overlord::tests::models`: `model_base_leaves_a_batch_id_suffix_alone`; `model_base_strips_omniroute_and_a_trailing_thinking_level`; `validate_accepts_a_provider_alias_that_tails_one_enabled_entry`; `validate_accepts_a_provider_qualified_enabled_id_with_or_without_a_level`; `validate_accepts_openrouters_tilde_routing_aliases`; `validate_refuses_a_misspelled_id`; `validate_strips_every_suffix_agents_parser_takes`
- `overlord::tests::notice`: `a_refused_prompt_is_the_notice_error`
- `overlord::tests::omp_readiness`: `overlords_own_executable_is_the_override_else_this_one`
- `overlord::tests::plugin_check_loop`: `without_a_chrome_the_error_names_where_it_looked_and_how_to_set_one`
- `overlord::tests::plugins`: `a_grant_key_ignores_the_order_of_permissions_and_scopes_but_not_their_content`; `dev_folders_are_absolute_or_under_home`; `the_kit_goes_before_head_and_body_closers_wherever_they_are_and_at_the_edges_when_missing`; `the_overlord_repository_is_recognised_in_every_form_a_marketplace_source_takes`; `two_sources_are_the_same_marketplace_in_any_spelling_of_one_github_repository`
- `overlord::tests::rpc_backend`: `on_runtime_runs_an_op_to_its_end_when_its_answer_is_dropped`
- `overlord::tests::secrets`: `a_bang_value_resolves_through_its_command_and_a_failing_one_is_skipped_naming_it`; `takes_1_byte_to_64_kib`
- `overlord::tests::spawn_special::placement_guard`: `with_no_node_enrolled_place_returns_central_for_every_request`
- `overlord::tests::swarm_alert_facts`: `a_host_alert_is_a_panel_only_alert_named_by_its_caller_and_episode`; `a_schedule_that_fires_nothing_is_its_own_alert_beside_the_failed_runs`
- `overlord::tests::ticket_card`: `says_the_card_in_words`
- `overlord::tests::usage_status`: `a_read_afresh_asks_mimic_again_whatever_is_held`
- `overlord::tests::vigie_client`: `an_answer_is_classified_by_its_status`; `the_backoff_doubles_from_one_second_to_five_minutes_without_end`; `the_timeout_classes_are_the_contracts_table`; `tickets_are_removed_at_every_depth_and_nothing_else`
- `overlord::tests::vigie_edges`: `what_vigie_answers_when_it_took_nothing_becomes_the_refusal_its_status_names`
- `overlord::tests::vigie_handoff`: `only_an_in_progress_todo_that_carries_the_hand_off_note_is_with_the_main_session`
- `overlord::tests::watch429`: `a_failed_read_says_why_and_is_no_missing_mimic`; `t0_is_the_ts_date`
- `overlord::tests::watcher_call`: `a_mimic_that_is_not_set_up_fails_the_call_before_any_request`
- `overlord::titles::tests`: `a_hash_changes_with_the_key_and_the_text`
- `overlord::tool_pins::tests`: `a_row_pins_a_fork_build_by_its_semver_pre_release`
- `overlord::upgrade::panel::tests`: `a_row_handed_to_the_job_is_running`
- `overlord::upgrade::pin::tests`: `a_failure_names_why_and_the_log_and_offers_the_retry`; `a_host_that_installs_releases_itself_gets_the_announcement_without_a_command`; `a_newer_release_offers_the_upgrade_and_none_closes_the_pin`; `an_apt_server_names_itself_and_its_units_log_and_offers_the_retry`; `the_run_offers_nothing`
- `overlord::upgrade::release::tests`: `no_login_says_there_is_no_way_to_read_github`
- `overlord::upgrade::run::tests`: `a_job_that_took_no_request_names_no_log_when_there_is_no_job`
- `overlord::upgrade::source::tests`: `apt_and_the_stack_install_now_and_the_rest_leave_it_to_the_host`
- `overlord::vault::route::tests`: `no_provider_takes_the_node_s_first_of_1password_then_bitwarden`; `the_node_id_orders_nodes_the_preference_does_not_name`
- `overlord::vault::template::tests`: `a_ref_holds_spaces_in_its_vault_item_and_field_but_no_newline_or_brace`
- `overlord::vault::tests`: `a_load_replaces_the_node_s_grants_and_leaves_other_nodes_alone`
- `overlord::vocab::tests`: `brief_terms_give_every_term_its_six_placeholders`; `the_user_is_named_in_every_prompt_once_given_and_is_the_user_until_then`; `words_say_their_case_their_plural_and_their_article`
- `overlord::watcher::call::tests`: `a_mimic_tier_keeps_its_level`; `the_default_is_sonnet_on_mimic_at_low_effort`
- `overlord::watcher::run::tests`: `the_next_run_never_lands_in_the_past`
