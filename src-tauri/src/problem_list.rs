//! What can go wrong in Hizou: a number that never changes, where it was, what happened, what to
//! try. These words are all the problem log ever says (see problems.rs, and trouble.rs for why it says
//! less here than in the other apps).

pub const APP: &str = "Hizou";

/// Hizou's own source files, the only names an entry may give as its place. A test compares them
/// with the folders in `SOURCES`.
pub const FILES: &[&str] = &[
    "ai.rs", "bring.rs", "clip.rs", "cut.rs", "db.rs", "desktop.rs", "dupes.rs", "edit.rs", "exif.rs", "eye.rs", "files.rs", "finger.rs", "folderhost.rs", "gate.rs", "import.rs", "kept.rs", "language.rs", "leave.rs", "lib.rs", "library.rs", "main.rs", "make.rs", "make_test.rs",
    "media.rs", "mod.rs", "mpv.rs", "order.rs", "own.rs", "player.rs", "problem_list.rs", "problems.rs", "problems_test.rs", "safe.rs", "safe_test.rs", "scan.rs", "secure.rs", "shade.rs", "shutdown.rs", "stage.rs", "tagger.rs", "tags.rs", "thumbs.rs",
    "trash.rs", "trouble.rs", "turn.rs", "update.rs", "vault.rs", "vfs.rs", "win.rs", "winstate.rs", "words.rs",
];
#[cfg(test)]
pub const SOURCES: &[&str] = &["src"];

crate::problems! {
    Crash = 1, "Inside Hizou", "Something failed that shouldn't have.", "If it keeps happening, copy the report below and send it to whoever helps you with Hizou.";
    ClosedUnexpectedly = 2, "The last time Hizou was open", "It ended without closing. It crashed, or it was ended from outside, in Task Manager for example.", "If it keeps happening, look for other entries from the same day.";
    Page = 3, "Hizou's window", "Part of the window stopped working.", "Close Hizou and open it again.";
    Screen = 4, "Hizou's window", "The whole window stopped working.", "Close Hizou and open it again.";

    LibraryOpen = 10, "Opening the library", "Hizou couldn't open its own library.", "Check that the disk isn't full and that no other program is using Hizou's folder, then start Hizou again.";
    LibraryDamaged = 11, "Opening the library", "The library was damaged, and Hizou offered its newest backup.", "Check the disk if it happens again.";
    Backup = 12, "Keeping a backup", "The daily backup of Hizou's library couldn't be made.", "Check that the disk isn't full.";
    Look = 13, "Looking for changes", "Hizou couldn't finish looking through its folders.", "Press Check for changes in the settings again.";

    Player = 20, "Playing", "The player couldn't be started.", "Run Hizou's setup again. It puts the missing part back.";
    Play = 21, "Playing", "A video couldn't be opened.", "Check that its drive is connected. If other programs can't play it either, the file is damaged.";

    Edit = 30, "Saving a picture", "The changed picture couldn't be saved. The old one wasn't touched.", "Check that the disk isn't full, then try again.";
    Cut = 31, "Saving a video", "The new video couldn't be saved. The old one wasn't touched.", "Check that the disk isn't full, then try again.";
    Work = 32, "A longer job", "It stopped before it was done.", "Start it again: Hizou goes on where it stopped. Check that the disk isn't full and that its drive is connected.";
    Stash = 34, "Bringing a library over from Stash", "It stopped before it was done.", "Close Stash and start it again.";

    Tagger = 40, "Automatic tags", "The tagger couldn't go on.", "Switch it off and on again in the settings of the tags.";

    UpdateCheck = 60, "Looking for updates", "GitHub couldn't be reached, or didn't answer properly.", "Check the internet connection, or try again later.";
    UpdateDownload = 61, "Updating Hizou", "The download stopped before it was complete.", "Check the internet connection and try again.";
    UpdateSave = 63, "Updating Hizou", "The update couldn't be saved.", "Check that the disk isn't full.";
    UpdateUnsafe = 64, "Updating Hizou", "The update couldn't be proven to be ours, so it wasn't used.", "Try again later. If it stays, download Hizou from its GitHub page.";
    UpdateStart = 65, "Updating Hizou", "The update's setup couldn't be started.", "An antivirus may have stopped it. Download Hizou from its GitHub page.";
}
