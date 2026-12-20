use super::*;

#[test]
fn native_profile_process_group_ceiling_counts_distinct_profiles_only() {
    let profiles: Vec<_> = (1..=MAX_NATIVE_PROFILE_PROCESS_GROUPS)
        .map(|id| ProfileId::from(id as u128))
        .collect();
    let existing = profiles[0];
    let new = ProfileId::from(10_000);

    assert!(profile_process_group_capacity_allows(
        profiles.iter().copied().chain([existing, existing]),
        existing,
    ));
    assert!(!profile_process_group_capacity_allows(
        profiles.iter().copied().chain([profiles[0]]),
        new,
    ));
    assert!(profile_process_group_capacity_allows(
        profiles[..MAX_NATIVE_PROFILE_PROCESS_GROUPS - 1]
            .iter()
            .copied(),
        new,
    ));
}

#[test]
fn profile_id_never_crosses_durable_and_ephemeral_storage_classes() {
    let durable_first = ProfileId::from(31);
    let ephemeral_first = ProfileId::from(32);
    let mut bindings = HashMap::new();

    assert!(bind_profile_persistence_class(
        &mut bindings,
        Partition::Default(durable_first)
    ));
    assert!(bind_profile_persistence_class(
        &mut bindings,
        Partition::Persistent(durable_first)
    ));
    assert!(!bind_profile_persistence_class(
        &mut bindings,
        Partition::Ephemeral(durable_first)
    ));
    assert!(bind_profile_persistence_class(
        &mut bindings,
        Partition::Default(durable_first)
    ));

    assert!(bind_profile_persistence_class(
        &mut bindings,
        Partition::Ephemeral(ephemeral_first)
    ));
    assert!(!bind_profile_persistence_class(
        &mut bindings,
        Partition::Default(ephemeral_first)
    ));
    assert!(!bind_profile_persistence_class(
        &mut bindings,
        Partition::Persistent(ephemeral_first)
    ));
    assert!(bind_profile_persistence_class(
        &mut bindings,
        Partition::Ephemeral(ephemeral_first)
    ));
}

#[test]
fn profile_scoped_values_reuse_within_profile_and_isolate_profiles() {
    let first = ProfileId::from(41);
    let second = ProfileId::from(42);
    let mut values = HashMap::new();
    let mut next = 100usize;

    let first_value = profile_scoped_value(&mut values, first, || {
        next += 1;
        Ok::<_, ()>(next)
    })
    .unwrap();
    let first_again = profile_scoped_value(&mut values, first, || {
        next += 1;
        Ok::<_, ()>(next)
    })
    .unwrap();
    let second_value = profile_scoped_value(&mut values, second, || {
        next += 1;
        Ok::<_, ()>(next)
    })
    .unwrap();

    assert_eq!(first_value, first_again);
    assert_ne!(first_value, second_value);
    assert_eq!(
        next, 102,
        "the same profile must not invoke the factory twice"
    );
    assert!(profile_value_is_isolated(
        &values,
        first,
        &first_value,
        |left, right| left == right,
    ));

    values.insert(second, first_value);
    assert!(!profile_value_is_isolated(
        &values,
        first,
        &first_value,
        |left, right| left == right,
    ));
}

#[test]
fn profile_persistence_binding_is_bounded_without_evicting_old_proof() {
    let mut bindings = HashMap::new();
    for value in 0..MAX_PROFILE_PERSISTENCE_BINDINGS {
        assert!(bind_profile_persistence_class(
            &mut bindings,
            Partition::Persistent(ProfileId::from(value as u128 + 1))
        ));
    }
    assert!(!bind_profile_persistence_class(
        &mut bindings,
        Partition::Persistent(ProfileId::from(
            MAX_PROFILE_PERSISTENCE_BINDINGS as u128 + 1
        ))
    ));
    assert!(bind_profile_persistence_class(
        &mut bindings,
        Partition::Default(ProfileId::from(1))
    ));
    assert!(!bind_profile_persistence_class(
        &mut bindings,
        Partition::Ephemeral(ProfileId::from(1))
    ));
}

#[test]
fn failed_profile_erasure_stays_tombstoned_and_is_retryable() {
    use std::sync::mpsc;

    let profile = ProfileId::from(44);
    let mut tombstones = HashSet::new();
    let mut attempts = HashMap::new();

    let (first_tx, first_rx) = mpsc::channel();
    let first = crate::erasure::Completion::start(
        Box::new(move |outcome| {
            first_tx.send(outcome).unwrap();
        }),
        Arc::new(AtomicBool::new(true)),
    );
    assert!(admit_profile_erasure(
        &mut tombstones,
        &mut attempts,
        profile,
        &first
    ));
    assert!(tombstones.contains(&profile));

    let (duplicate_tx, duplicate_rx) = mpsc::channel();
    let duplicate = crate::erasure::Completion::start(
        Box::new(move |outcome| {
            duplicate_tx.send(outcome).unwrap();
        }),
        Arc::new(AtomicBool::new(true)),
    );
    assert!(!admit_profile_erasure(
        &mut tombstones,
        &mut attempts,
        profile,
        &duplicate
    ));
    assert_eq!(
        duplicate_rx
            .recv_timeout(std::time::Duration::from_millis(100))
            .unwrap(),
        zephium_core::ports::engine::ProfileDataErasureOutcome::Failed
    );

    first.finish(zephium_core::ports::engine::ProfileDataErasureOutcome::Failed);
    assert_eq!(
        first_rx
            .recv_timeout(std::time::Duration::from_millis(100))
            .unwrap(),
        zephium_core::ports::engine::ProfileDataErasureOutcome::Failed
    );
    assert!(tombstones.contains(&profile));

    let retry =
        crate::erasure::Completion::start(Box::new(|_| {}), Arc::new(AtomicBool::new(true)));
    assert!(admit_profile_erasure(
        &mut tombstones,
        &mut attempts,
        profile,
        &retry
    ));
    assert!(tombstones.contains(&profile));
    retry.finish(zephium_core::ports::engine::ProfileDataErasureOutcome::Verified);
}

#[test]
fn caller_timeout_before_host_dispatch_still_tombstones_and_blocks_retry() {
    use std::sync::mpsc;

    let profile = ProfileId::from(45);
    let mut tombstones = HashSet::new();
    let mut attempts = HashMap::new();
    let (tx, rx) = mpsc::channel();
    let delayed = crate::erasure::Completion::start(
        Box::new(move |outcome| {
            tx.send(outcome).unwrap();
        }),
        Arc::new(AtomicBool::new(true)),
    );

    delayed.report_unsettled(zephium_core::ports::engine::ProfileDataErasureOutcome::TimedOut);
    assert_eq!(
        rx.recv_timeout(std::time::Duration::from_millis(100))
            .unwrap(),
        zephium_core::ports::engine::ProfileDataErasureOutcome::TimedOut
    );
    assert!(admit_profile_erasure(
        &mut tombstones,
        &mut attempts,
        profile,
        &delayed
    ));
    assert!(tombstones.contains(&profile));

    let retry =
        crate::erasure::Completion::start(Box::new(|_| {}), Arc::new(AtomicBool::new(true)));
    assert!(!admit_profile_erasure(
        &mut tombstones,
        &mut attempts,
        profile,
        &retry
    ));

    delayed.finish(zephium_core::ports::engine::ProfileDataErasureOutcome::Verified);
    let settled_retry =
        crate::erasure::Completion::start(Box::new(|_| {}), Arc::new(AtomicBool::new(true)));
    assert!(admit_profile_erasure(
        &mut tombstones,
        &mut attempts,
        profile,
        &settled_retry
    ));
    settled_retry.finish(zephium_core::ports::engine::ProfileDataErasureOutcome::Verified);
}

#[test]
fn host_erasure_proof_maps_reject_new_profiles_at_profile_bound() {
    use std::sync::mpsc;

    let mut tombstones = HashSet::new();
    let mut attempts = HashMap::new();
    for value in 0..zephium_core::session::MAX_SESSION_PROFILES {
        let profile = ProfileId::from(value as u128 + 1);
        tombstones.insert(profile);
        attempts.insert(profile, Arc::new(AtomicBool::new(false)));
    }
    let (tx, rx) = mpsc::channel();
    let completion = crate::erasure::Completion::start(
        Box::new(move |outcome| tx.send(outcome).unwrap()),
        Arc::new(AtomicBool::new(true)),
    );

    assert!(!admit_profile_erasure(
        &mut tombstones,
        &mut attempts,
        ProfileId::from(100_000),
        &completion,
    ));
    assert_eq!(
        rx.recv_timeout(std::time::Duration::from_millis(100))
            .unwrap(),
        zephium_core::ports::engine::ProfileDataErasureOutcome::Failed
    );
    assert_eq!(
        tombstones.len(),
        zephium_core::session::MAX_SESSION_PROFILES
    );
    assert_eq!(attempts.len(), zephium_core::session::MAX_SESSION_PROFILES);
}

#[test]
fn attempted_webview2_construction_prevents_empty_maps_from_proving_absence() {
    assert!(browser_group_absence_is_proven(false, false, false));
    assert!(!browser_group_absence_is_proven(false, false, true));
    assert!(!browser_group_absence_is_proven(true, false, false));
    assert!(!browser_group_absence_is_proven(false, true, false));
}

#[test]
fn recovery_requires_a_present_exact_signalled_browser_process() {
    assert!(exact_browser_process_exit_proves_recovery(
        Some((41, true)),
        41,
        41,
        true,
    ));
    assert!(!exact_browser_process_exit_proves_recovery(
        None, 41, 41, true,
    ));
    assert!(!exact_browser_process_exit_proves_recovery(
        Some((41, false)),
        41,
        41,
        true,
    ));
    assert!(!exact_browser_process_exit_proves_recovery(
        Some((42, true)),
        41,
        41,
        true,
    ));
    assert!(!exact_browser_process_exit_proves_recovery(
        Some((41, true)),
        41,
        42,
        true,
    ));
    assert!(!exact_browser_process_exit_proves_recovery(
        Some((41, true)),
        41,
        41,
        false,
    ));
}

#[test]
fn successful_windows_profile_erasure_restores_the_shutdown_map_invariant() {
    assert_eq!(
        transferred_erasure_exit_settlement(41, 41, true, true, false),
        TransferredErasureExitSettlement::Proven
    );
    assert!(
        !windows_profile_provenance_presence_is_consistent(false, false, true, false),
        "an observer without its original retained HANDLE must block shutdown"
    );
    assert!(
        windows_profile_provenance_presence_is_consistent(false, false, false, false),
        "the exact exit callback releases the retained process and observer together"
    );

    assert_eq!(
        transferred_erasure_exit_settlement(41, 41, true, false, true),
        TransferredErasureExitSettlement::Invalid
    );
    assert_eq!(
        transferred_erasure_exit_settlement(41, 41, false, true, false),
        TransferredErasureExitSettlement::Stale
    );
    assert_eq!(
        transferred_erasure_exit_settlement(41, 41, true, false, false),
        TransferredErasureExitSettlement::Pending
    );
}

#[test]
fn windows_erasure_shutdown_requires_the_original_retained_process_pair() {
    assert!(windows_erasure_provenance_is_consistent(
        false,
        false,
        true,
        Some(41),
        Some((41, false)),
    ));
    for (environment, version, tombstone, process, observer) in [
        (false, false, true, None, Some((41, false))),
        (false, false, true, Some(41), None),
        (false, false, true, Some(42), Some((41, false))),
        (false, false, true, Some(41), Some((41, true))),
        (false, false, false, Some(41), Some((41, false))),
        (true, false, true, Some(41), Some((41, false))),
        (false, true, true, Some(41), Some((41, false))),
    ] {
        assert!(!windows_erasure_provenance_is_consistent(
            environment,
            version,
            tombstone,
            process,
            observer,
        ));
    }
    // Pending erasure is a distinct owned state, not a general exemption for
    // an orphaned observer or an incomplete ordinary profile environment.
    assert!(!windows_profile_provenance_presence_is_consistent(
        false, false, true, false
    ));
    assert!(!windows_profile_provenance_presence_is_consistent(
        false, true, true, false
    ));
}

#[test]
fn transferred_erasure_exit_waits_for_the_original_handle_and_shutdown_owner() {
    use TransferredErasureExitSettlement::*;
    assert_eq!(
        transferred_erasure_handle_settlement(Proven, Some((41, true)), 41, false),
        Proven
    );
    assert_eq!(
        transferred_erasure_handle_settlement(Proven, Some((41, false)), 41, false),
        Pending
    );
    assert_eq!(
        transferred_erasure_handle_settlement(Proven, Some((42, true)), 41, false),
        Invalid
    );
    assert_eq!(
        transferred_erasure_handle_settlement(Proven, None, 41, false),
        Invalid
    );
    // The global worker already owns the original HANDLE/proof after drainage;
    // a queued late callback cannot invent missing provenance or take it back.
    assert_eq!(
        transferred_erasure_handle_settlement(Proven, None, 41, true),
        Pending
    );
    for observed in [Pending, Stale, Invalid] {
        assert_eq!(
            transferred_erasure_handle_settlement(observed, Some((41, true)), 41, false),
            observed
        );
    }
}

#[test]
fn delayed_erasure_handle_signal_releases_capacity_without_another_exit_event() {
    let profiles: Vec<_> = (0..MAX_NATIVE_PROFILE_PROCESS_GROUPS)
        .map(|_| ProfileId::generate())
        .collect();
    let erased = profiles[0];
    let requested = ProfileId::generate();
    let mut retained: HashSet<_> = profiles.into_iter().collect();
    assert!(!profile_process_group_capacity_allows(
        retained.iter().copied(),
        requested
    ));

    // The Environment5 proof already arrived; the original HANDLE has not
    // signalled yet. Admission must continue counting that exact group.
    assert!(!windows_erasure_pair_is_reapable(
        false,
        false,
        true,
        Some((41, false)),
        Some((41, false, true)),
    ));
    assert!(!profile_process_group_capacity_allows(
        retained.iter().copied(),
        requested
    ));

    // Without another event, the next admission may release only the exact
    // tombstoned pair after the original handle signals.
    if windows_erasure_pair_is_reapable(
        false,
        false,
        true,
        Some((41, true)),
        Some((41, false, true)),
    ) {
        retained.remove(&erased);
    }
    assert!(profile_process_group_capacity_allows(
        retained.iter().copied(),
        requested
    ));
    for (environment, version, tombstone, process, observer) in [
        (
            false,
            false,
            true,
            Some((41, true)),
            Some((41, false, false)),
        ),
        (false, false, true, Some((41, true)), Some((41, true, true))),
        (
            false,
            false,
            true,
            Some((42, true)),
            Some((41, false, true)),
        ),
        (false, false, true, None, Some((41, false, true))),
        (false, false, true, Some((41, true)), None),
        (
            false,
            false,
            false,
            Some((41, true)),
            Some((41, false, true)),
        ),
        (true, false, true, Some((41, true)), Some((41, false, true))),
        (false, true, true, Some((41, true)), Some((41, false, true))),
    ] {
        assert!(!windows_erasure_pair_is_reapable(
            environment,
            version,
            tombstone,
            process,
            observer
        ));
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn linux_manager_release_is_exact_attempt_and_terminal_only() {
    let completed = Arc::new(AtomicBool::new(true));
    let replacement = Arc::new(AtomicBool::new(false));

    assert!(!linux_erasure_release_matches(Some(&completed), &completed));
    completed.store(false, Ordering::Release);
    assert!(linux_erasure_release_matches(Some(&completed), &completed));
    assert!(!linux_erasure_release_matches(
        Some(&replacement),
        &completed
    ));
    assert!(!linux_erasure_release_matches(None, &completed));
}

#[test]
fn macos_store_release_is_exact_attempt_and_terminal_only() {
    let completed = Arc::new(AtomicBool::new(true));
    let replacement = Arc::new(AtomicBool::new(false));

    assert!(!macos_erasure_release_matches(Some(&completed), &completed));
    completed.store(false, Ordering::Release);
    assert!(macos_erasure_release_matches(Some(&completed), &completed));
    assert!(!macos_erasure_release_matches(
        Some(&replacement),
        &completed
    ));
    assert!(!macos_erasure_release_matches(None, &completed));
}

#[cfg(target_os = "windows")]
#[test]
fn a_reused_environment_whose_browser_exited_expects_a_new_one() {
    assert!(bootstrap_starts_browser(false, false));
    assert!(bootstrap_starts_browser(true, false));
    assert!(!bootstrap_starts_browser(true, true));
}

#[test]
fn a_failed_provenance_check_is_named_without_process_details() {
    let all = || ProvenanceCheck {
        same_process: true,
        observer_for_process: true,
        exit_unobserved: true,
        process_running: true,
        same_environment: true,
        version_observed: true,
    };
    assert_eq!(failed_provenance(all()), "no single check failed");
    assert_eq!(
        failed_provenance(ProvenanceCheck {
            same_process: false,
            process_running: false,
            ..all()
        }),
        "the browser process changed, the browser process is no longer running"
    );
    assert_eq!(
        failed_provenance(ProvenanceCheck {
            version_observed: false,
            ..all()
        }),
        "no runtime version observer"
    );
}

#[cfg(target_os = "windows")]
#[test]
fn a_quarantine_offers_the_restart_once_and_names_the_runtime_first() {
    let profile = ProfileId::from(41);
    let mut quarantined = HashSet::new();
    let first = quarantine(&mut quarantined, profile);
    assert!(matches!(
        first,
        Some([
            EngineEvent::RuntimeRestartRequired,
            EngineEvent::ProfileRestartRequired { profile: named },
        ]) if named == profile
    ));
    assert!(quarantine(&mut quarantined, profile).is_none());
    assert!(quarantined.contains(&profile));
    // Both ways into quarantine tell chrome through this one place.
    let source = include_str!("../profiles.rs");
    let source = source.split("#[cfg(test)]").next().unwrap();
    assert_eq!(
        source
            .matches("quarantine(&mut self.unverifiable_browser_processes, profile)")
            .count(),
        2
    );
    assert_eq!(source.matches("self.announce(events)").count(), 2);
    assert_eq!(
        source
            .matches("EngineEvent::ProfileRestartRequired")
            .count(),
        1
    );
}

#[test]
fn a_set_store_is_durable_for_its_profile() {
    let profile = ProfileId::from(41);
    let mut classes = HashMap::new();
    assert!(bind_profile_persistence_class(
        &mut classes,
        Partition::Jar(profile, LoginSetId::from(0x05e7_0041))
    ));
    assert!(bind_profile_persistence_class(
        &mut classes,
        Partition::Persistent(profile)
    ));
    assert!(!bind_profile_persistence_class(
        &mut classes,
        Partition::Ephemeral(profile)
    ));
}

#[test]
fn a_set_belongs_to_one_profile_for_the_process() {
    let first = ProfileId::from(51);
    let second = ProfileId::from(52);
    let set = LoginSetId::from(0x05e7_0051);
    let classes = HashMap::from([
        (first, ProfilePersistenceClass::Durable),
        (second, ProfilePersistenceClass::Durable),
    ]);
    let mut owners = HashMap::new();
    let bound = bind_login_set_store(&mut owners, &classes, Partition::Jar(first, set));
    assert_eq!(bound, PLATFORM_HAS_LOGIN_SET_STORES);
    if !PLATFORM_HAS_LOGIN_SET_STORES {
        assert!(owners.is_empty());
        return;
    }
    assert!(bind_login_set_store(
        &mut owners,
        &classes,
        Partition::Jar(first, set)
    ));
    assert!(!bind_login_set_store(
        &mut owners,
        &classes,
        Partition::Jar(second, set)
    ));
    assert_eq!(owners.get(&set), Some(&first));
    // Other partitions pass untouched.
    for partition in [
        Partition::Persistent(second),
        Partition::Default(second),
        Partition::Ephemeral(ProfileId::from(53)),
    ] {
        assert!(bind_login_set_store(&mut owners, &classes, partition));
    }
    assert_eq!(owners.len(), 1);
}

#[test]
fn a_set_store_never_names_a_profile_or_work_store() {
    if !PLATFORM_HAS_LOGIN_SET_STORES {
        return;
    }
    let profile = ProfileId::from(61);
    let other = ProfileId::from(62);
    let classes = HashMap::from([(other, ProfilePersistenceClass::Durable)]);
    let mut owners = HashMap::new();
    for set in [
        LoginSetId::from_bytes(profile.bytes()),
        LoginSetId::from_bytes(other.bytes()),
        LoginSetId::from_bytes(crate::work_website_data::identifier(profile)),
        LoginSetId::from_bytes(crate::work_website_data::identifier(other)),
    ] {
        assert!(!bind_login_set_store(
            &mut owners,
            &classes,
            Partition::Jar(profile, set)
        ));
    }
    assert!(owners.is_empty());
    // A profile whose own store is a bound set's is refused in turn.
    let set = LoginSetId::from(0x05e7_0061);
    assert!(bind_login_set_store(
        &mut owners,
        &classes,
        Partition::Jar(profile, set)
    ));
    let alias = ProfileId::from_bytes(set.bytes());
    assert!(!bind_login_set_store(
        &mut owners,
        &classes,
        Partition::Persistent(alias)
    ));
}

#[test]
fn set_bindings_are_bounded() {
    if !PLATFORM_HAS_LOGIN_SET_STORES {
        return;
    }
    let profile = ProfileId::from(71);
    let classes = HashMap::new();
    let mut owners = HashMap::new();
    for n in 0..MAX_LOGIN_SET_BINDINGS {
        assert!(bind_login_set_store(
            &mut owners,
            &classes,
            Partition::Jar(profile, LoginSetId::from(0x05e7_0000 + n as u128))
        ));
    }
    assert!(!bind_login_set_store(
        &mut owners,
        &classes,
        Partition::Jar(profile, LoginSetId::from(0x05e8_0000))
    ));
}

#[test]
fn profile_erasure_lists_every_set_store_of_the_profile_and_no_other() {
    let profile = ProfileId::from(81);
    let other = ProfileId::from(82);
    let named = LoginSetId::from(0x05e7_0081);
    let opened = LoginSetId::from(0x05e7_0082);
    let both = LoginSetId::from(0x05e7_0083);
    let theirs = LoginSetId::from(0x05e7_0084);
    let owners = HashMap::from([(opened, profile), (both, profile), (theirs, other)]);
    let plan = login_set_stores_to_erase(
        profile,
        &[
            named,
            both,
            both,
            theirs,
            LoginSetId::from_bytes(other.bytes()),
            LoginSetId::from_bytes(crate::work_website_data::identifier(profile)),
        ],
        &owners,
        [other],
    );
    assert_eq!(plan, vec![named.bytes(), opened.bytes(), both.bytes()]);
    assert!(!plan.contains(&profile.bytes()));
    assert!(!plan.contains(&theirs.bytes()));
}

#[test]
fn a_profile_without_sets_erases_no_set_store() {
    let profile = ProfileId::from(91);
    let owners = HashMap::from([(LoginSetId::from(0x05e7_0091), ProfileId::from(92))]);
    assert!(login_set_stores_to_erase(profile, &[], &owners, []).is_empty());
}
