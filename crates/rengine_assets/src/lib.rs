//! Process-local, typed asset pools. Persist stable project IDs separately.

pub mod blender;
mod character;
mod glb;
pub use character::{Locomotion, Motion};
mod model;

pub use model::{MAX_GLB_BYTES, Model, ModelError, ModelPart, ModelVertex};

use std::{
    collections::TryReserveError,
    marker::PhantomData,
    sync::atomic::{AtomicU64, Ordering},
};

use slotmap::{DefaultKey, SlotMap};
use thiserror::Error;

/// A lightweight reference valid only in the pool that issued it.
#[derive(Debug)]
pub struct Handle<T> {
    pool: u64,
    key: DefaultKey,
    marker: PhantomData<fn() -> T>,
}

// Copying a key must work even when the underlying GPU or audio asset is unique.
impl<T> Copy for Handle<T> {}

impl<T> Clone for Handle<T> {
    fn clone(&self) -> Self {
        *self
    }
}

/// Failures when allocating or resolving assets.
#[derive(Debug, Error)]
pub enum AssetError {
    /// The handle is stale or belongs to another pool.
    #[error("invalid asset handle")]
    InvalidHandle,
    /// The process or pool has exhausted its identifier space.
    #[error("asset identifier space exhausted")]
    Capacity,
    /// The pool could not grow to fit a new asset.
    #[error("cannot reserve asset storage")]
    Allocation(#[from] TryReserveError),
}

/// Stores one asset type and invalidates its handles on removal.
pub struct AssetPool<T> {
    id: u64,
    entries: SlotMap<DefaultKey, T>,
}

impl<T> AssetPool<T> {
    /// Create an independent pool, even if another pool holds the same type.
    pub fn new() -> Result<Self, AssetError> {
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        let id = NEXT_ID
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .map_err(|_| AssetError::Capacity)?;
        Ok(Self {
            id,
            entries: SlotMap::new(),
        })
    }

    /// Store an asset and return its generational key.
    pub fn insert(&mut self, asset: T) -> Result<Handle<T>, AssetError> {
        // Slot zero is reserved for the slot map's sentinel.
        if self.entries.len() >= u32::MAX as usize - 1 {
            return Err(AssetError::Capacity);
        }
        self.entries.try_reserve(1)?;
        Ok(Handle {
            pool: self.id,
            key: self.entries.insert(asset),
            marker: PhantomData,
        })
    }

    /// Borrow an asset if its pool and generation still match.
    pub fn get(&self, handle: Handle<T>) -> Result<&T, AssetError> {
        self.entries
            .get(self.key(handle)?)
            .ok_or(AssetError::InvalidHandle)
    }

    /// Edit an asset without invalidating existing handles.
    pub fn get_mut(&mut self, handle: Handle<T>) -> Result<&mut T, AssetError> {
        self.entries
            .get_mut(self.key(handle)?)
            .ok_or(AssetError::InvalidHandle)
    }

    /// Take ownership of the asset and invalidate every copy of its handle.
    pub fn remove(&mut self, handle: Handle<T>) -> Result<T, AssetError> {
        self.entries
            .remove(self.key(handle)?)
            .ok_or(AssetError::InvalidHandle)
    }

    fn key(&self, handle: Handle<T>) -> Result<DefaultKey, AssetError> {
        (handle.pool == self.id)
            .then_some(handle.key)
            .ok_or(AssetError::InvalidHandle)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_handles_cannot_access_a_replacement() -> Result<(), AssetError> {
        let mut pool = AssetPool::new()?;
        let old = pool.insert(String::from("oak"))?;
        assert_eq!(pool.remove(old)?, "oak");
        let new = pool.insert(String::from("pine"))?;
        assert!(matches!(pool.get(old), Err(AssetError::InvalidHandle)));
        assert!(matches!(pool.get_mut(old), Err(AssetError::InvalidHandle)));
        assert!(matches!(pool.remove(old), Err(AssetError::InvalidHandle)));
        assert_eq!(pool.get(new)?, "pine");
        Ok(())
    }

    #[test]
    fn handles_are_scoped_to_their_originating_pool() -> Result<(), AssetError> {
        let mut edit = AssetPool::new()?;
        let mut play = AssetPool::new()?;
        let original = edit.insert(10)?;
        let local = play.insert(10)?;
        assert!(matches!(
            play.remove(original),
            Err(AssetError::InvalidHandle)
        ));
        *play.get_mut(local)? += 1;
        assert_eq!(*play.get(local)?, 11);
        assert_eq!(*edit.get(original)?, 10);
        Ok(())
    }
}
