//! Changed projections. Combining updates never copies the underlying data.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct CoreDelta(u32);
impl CoreDelta {
    pub const AUTH: Self = Self(1 << 0);
    pub const CONNECTION: Self = Self(1 << 1);
    pub const CHAT_LIST: Self = Self(1 << 2);
    pub const ACTIVE_CHAT: Self = Self(1 << 3);
    pub const TIMELINE: Self = Self(1 << 4);
    pub const COMPOSER: Self = Self(1 << 5);
    pub const MEDIA_READY: Self = Self(1 << 6);
    pub const CHAT_INFO: Self = Self(1 << 7);
    pub const OVERLAY: Self = Self(1 << 8);
    pub const NOTICE: Self = Self(1 << 9);
    pub const SETTINGS: Self = Self(1 << 10);
    pub const AVATARS: Self = Self(1 << 11);
    pub const FILES: Self = Self(1 << 12);
    pub const ALL: Self = Self((1 << 13) - 1);
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}
impl std::ops::BitOr for CoreDelta {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}
impl std::ops::BitOrAssign for CoreDelta {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}
