//! Tests of the application's own logic and of whole machines built from
//! profiles (those need the ROMs and disks and skip without them).

mod clock_tests;

mod pace_tests;

mod folder_pack_tests;

mod disk_io_tests;

mod wav_tests;

mod quadra_tests;

mod g3_tests;

mod g3bw_tests;

mod input_tests;

mod chooser_tests;

mod pci_card_tests;

mod g4_tests;

mod folder_removal_tests;

mod host_folder_tests;

mod load_tests;

mod background_load_tests;

mod three_state_tests;

mod cd_eject_tests;

mod blank_floppy_tests;

mod drop_tests;

mod advanced_tests;

mod capture_tests;

mod clipboard_tests;

mod refused_floppy_tests;

mod host_key_tests;

/// The test matrix's configurations (docs/test-matrix.md), each built from
/// its profile in `configs/` as the app builds it, on scratch copies of
/// its disks, and walked through its checklist headlessly.
mod matrix_tests;

mod lciii_profile_tests;

mod pm8500_tests;

mod pdm_tests;

mod mark_driver_tests;

mod scsi_cd_start_tests;

mod state_sweep_tests;
