//! The 61 past input faults (past-faults.json), replayed on the new core.
//!
//! Each fault of the core has a test that plays the shortest order that
//! showed it and says what has to arrive where. scripts/input-mutations.py
//! puts each fault back into a copy of the source and requires that test to
//! fail.
mod past_faults {
    mod destination;
    mod fences;
    mod handback;
    mod presses;
    mod records;
    mod replay;
    mod surfaces;
}
