//! Where each choice goes in a menu: Discord's rows in the order its client
//! has them, with a line between its groups, and Yapfast's own under them.

use yapfast_core::application::MenuChoice::{self, *};

/// A menu whose rows Discord's client lays out its own way.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Someone in a server, a group DM or the friends list.
    Person,
    /// A row of the DM list: one person's, and a group's.
    Dm,
    Group,
    /// A server's channel, category, thread or forum post.
    Channel,
    Category,
    Thread,
    /// A server's icon, and the menu under its name.
    Server,
    Header,
    /// The empty space of a server's channel list.
    Blank,
    Folder,
}

/// What someone's menu says of how this account stands with them.
const STANDING: [MenuChoice; 10] = [
    Apps,
    InviteToServer,
    AddFriend,
    AcceptFriend,
    CancelFriendRequest,
    Unfriend,
    Ignore,
    Unignore,
    Block,
    Unblock,
];

fn groups(kind: Kind) -> &'static [&'static [MenuChoice]] {
    match kind {
        Kind::Person => &[
            &[
                SpeakOnStage,
                RequestToSpeak,
                CancelRequestToSpeak,
                InviteToSpeak,
                LeaveStage,
                AskToStream,
                MoveToAudience,
            ],
            &[
                Profile,
                Mention,
                Message,
                Call,
                Ring,
                StopRinging,
                AddNote,
                AddNickname,
                EditNickname,
                WatchStream,
                CloseDm,
            ],
            &[RemoveFromGroup, TransferGroupOwnership],
            // A call's: `VOLUME`.
            &[],
            &[
                LocalMute,
                SoundboardMute,
                SelfMute,
                SelfDeafen,
                DisableVideo,
                VerificationCode,
                EditServerProfile,
                ServerNickname,
            ],
            &[Roles, MoveTo],
            &[Mute, Unmute],
            // `STAGE`.
            &[],
            &[
                RemoveFromThread,
                ServerMute,
                ServerDeafen,
                Disconnect,
                Verify,
                Unverify,
                Timeout,
                RemoveTimeout,
                Kick,
                Ban,
            ],
            &[TransferOwnership],
            &[CopyId],
        ],
        Kind::Dm => &[
            &[MarkRead, MarkUnread],
            &[Pin, Unpin, AddFavorite],
            &[
                Profile,
                Call,
                Ring,
                StopRinging,
                AddNote,
                AddNickname,
                EditNickname,
                WatchStream,
                CloseDm,
            ],
            &STANDING,
            &[Mute, Unmute],
            &[RemoveFavorite],
            &[CopyUserId, CopyId],
        ],
        Kind::Group => &[
            &[MarkRead, MarkUnread],
            &[Pin, Unpin, AddFavorite, EditGroup],
            &[Mute, Unmute],
            &[RemoveFavorite, LeaveGroup],
            &[CopyId],
        ],
        Kind::Channel => &[
            &[MarkRead, MarkUnread],
            &[AddFavorite],
            &[
                Invite,
                PinChannel,
                UnpinChannel,
                AddToChannelList,
                RemoveFromChannelList,
                UnfollowCategory,
                CopyLink,
            ],
            &[
                OpenChat,
                JoinQuietly,
                SetVoiceStatus,
                ClearVoiceStatus,
                TransferVoice,
            ],
            &[ChannelMute, ChannelNotifications],
            &[RehideSpoilers],
            &[MoveChannel],
            &[EditChannel, DuplicateChannel, CreateChannel, DeleteChannel],
            &[RemoveFavorite],
            &[CopyId],
        ],
        Kind::Category => &[
            &[MarkRead],
            &[
                AddToChannelList,
                RemoveFromChannelList,
                CollapseCategory,
                CollapseCategories,
            ],
            &[ChannelMute, ChannelNotifications],
            &[MoveChannel],
            &[EditChannel, CreateChannel, DeleteChannel],
            &[CopyId],
        ],
        Kind::Thread => &[
            &[MarkRead, MarkUnread],
            &[AddFavorite],
            &[
                JoinThread,
                CloseThread,
                ReopenThread,
                LockThread,
                UnlockThread,
                EditThread,
                EditThreadTags,
                CopyLink,
            ],
            &[ChannelMute, ChannelNotifications],
            &[ThreadInvitable, PinPost, UnpinPost, DeleteChannel],
            &[LeaveThread, RemoveFavorite],
            &[CopyId],
        ],
        Kind::Server => &[
            &[MarkRead],
            &[Invite],
            &[
                MuteServer,
                UnmuteServer,
                ServerNotifications,
                HideMuted,
                ShowAllChannels,
            ],
            &[ServerSettings, ServerPrivacy, EditServerProfile],
            &[CreateChannel, CreateCategory, CreateEvent],
            &[MoveServer],
            &[SecurityActions, EditSecurityActions, LeaveServer],
            &[CopyId],
        ],
        Kind::Header => &[
            &[ServerBoost, ServerTag],
            &[
                Invite,
                ServerSettings,
                ServerInsights,
                CreateChannel,
                CreateCategory,
                CreateEvent,
                ActiveThreads,
                AppDirectory,
            ],
            &[ShowAllChannels, ServerNotifications, ServerPrivacy],
            &[EditServerProfile, HideMuted],
            &[SecurityActions, EditSecurityActions, LeaveServer],
            &[CopyId],
        ],
        Kind::Blank => &[&[HideMuted], &[CreateChannel, CreateCategory, Invite]],
        Kind::Folder => &[
            &[MarkRead],
            &[MoveServer],
            &[FolderSettings, CloseFolders],
            // Yapfast's own, for all of the folder's servers.
            &[MuteFolder, UnmuteFolder, FolderNotifications],
            &[FolderServers],
        ],
    }
}

/// Where a choice goes in a menu: which group, and where in it. One
/// Discord's client doesn't have goes under all of its own.
pub fn spot(kind: Kind, choice: MenuChoice) -> (usize, usize) {
    let groups = groups(kind);
    let found = groups.iter().enumerate().find_map(|(group, choices)| {
        let at = choices.iter().position(|listed| *listed == choice)?;
        Some((group, at))
    });
    match found {
        // How this account stands with someone goes with what the call
        // offers about them, in one group under it.
        None if kind == Kind::Person => STANDING
            .iter()
            .position(|listed| *listed == choice)
            .map_or((groups.len(), 0), |at| (4, 100 + at)),
        found => found.unwrap_or((groups.len(), 0)),
    }
}

/// Where the rows of a call go in someone's menu, among [`spot`]'s groups:
/// their volume over the mutes, whether they're large among those, and the
/// stage's own over the moderation.
pub const VOLUME: (usize, usize) = (3, 0);
/// Right under View Verification Code, whose spot it shares.
pub const FOCUS: (usize, usize) = (4, 5);
pub const STAGE: (usize, usize) = (7, 0);
/// Yapfast's own, under Discord's.
pub const OWN: (usize, usize) = (100, 0);

/// Whether Discord's menu has the choice.
pub fn offers(kind: Kind, choice: MenuChoice) -> bool {
    groups(kind).iter().any(|group| group.contains(&choice))
}
