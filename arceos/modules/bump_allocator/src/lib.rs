#![no_std]

use allocator::{AllocError, AllocResult, BaseAllocator, ByteAllocator, PageAllocator};
use core::{alloc::Layout, ptr::NonNull};

/// A contiguous early-boot allocator. Byte allocations grow from the start
/// and page allocations grow from the end into the shared free space.
///
/// The byte cursor resets when the last live byte allocation is freed.
/// Page allocations remain reserved for the lifetime of the allocator.
pub struct EarlyAllocator<const SIZE: usize> {
    start: usize,
    end: usize,
    byte_pos: usize,
    page_pos: usize,
    live_byte_allocations: usize,
}

fn pages_in_range(start: usize, end: usize, page_size: usize) -> usize {
    let padding = start.wrapping_neg() & (page_size - 1);
    (end - start).saturating_sub(padding) / page_size
}

impl<const SIZE: usize> EarlyAllocator<SIZE> {
    pub const fn new() -> Self {
        assert!(SIZE.is_power_of_two());
        Self {
            start: 0,
            end: 0,
            byte_pos: 0,
            page_pos: 0,
            live_byte_allocations: 0,
        }
    }
}

impl<const SIZE: usize> BaseAllocator for EarlyAllocator<SIZE> {
    fn init(&mut self, start: usize, size: usize) {
        let end = start.checked_add(size).expect("allocator range overflows");
        self.start = start;
        self.end = end;
        self.byte_pos = start;
        self.page_pos = end;
        self.live_byte_allocations = 0;
    }

    fn add_memory(&mut self, start: usize, size: usize) -> AllocResult {
        let end = start.checked_add(size).ok_or(AllocError::InvalidParam)?;
        if size == 0 {
            return Ok(());
        }
        if self.start == self.end {
            self.init(start, size);
        } else if start == self.end && self.page_pos == self.end {
            self.end = end;
            self.page_pos = end;
        } else if end == self.start && self.live_byte_allocations == 0 {
            self.start = start;
            self.byte_pos = start;
        } else if start < self.end && end > self.start {
            return Err(AllocError::MemoryOverlap);
        } else {
            // Only an adjacent extension at an unused end can join the free interval.
            return Err(AllocError::InvalidParam);
        }
        Ok(())
    }
}

impl<const SIZE: usize> ByteAllocator for EarlyAllocator<SIZE> {
    fn alloc(&mut self, layout: Layout) -> AllocResult<NonNull<u8>> {
        let start = self.byte_pos.max(1);
        let padding = start.wrapping_neg() & (layout.align() - 1);
        let pos = start.checked_add(padding).ok_or(AllocError::NoMemory)?;
        let next = pos
            .checked_add(layout.size().max(1))
            .ok_or(AllocError::NoMemory)?;
        if next > self.page_pos {
            return Err(AllocError::NoMemory);
        }
        let ptr = NonNull::new(pos as *mut u8).ok_or(AllocError::NoMemory)?;
        self.byte_pos = next;
        self.live_byte_allocations += 1;
        Ok(ptr)
    }

    fn dealloc(&mut self, pos: NonNull<u8>, layout: Layout) {
        let pos = pos.as_ptr() as usize;
        debug_assert!(pos >= self.start && pos < self.byte_pos);
        debug_assert!(layout.size() <= self.byte_pos - pos);
        self.live_byte_allocations -= 1;
        if self.live_byte_allocations == 0 {
            self.byte_pos = self.start;
        }
    }

    fn total_bytes(&self) -> usize {
        self.end - self.start
    }

    fn used_bytes(&self) -> usize {
        self.byte_pos - self.start
    }

    fn available_bytes(&self) -> usize {
        self.page_pos - self.byte_pos
    }
}

impl<const SIZE: usize> PageAllocator for EarlyAllocator<SIZE> {
    const PAGE_SIZE: usize = SIZE;

    fn alloc_pages(&mut self, num_pages: usize, align_pow2: usize) -> AllocResult<usize> {
        if num_pages == 0 || !align_pow2.is_power_of_two() {
            return Err(AllocError::InvalidParam);
        }
        let size = num_pages.checked_mul(SIZE).ok_or(AllocError::NoMemory)?;
        let align = SIZE.max(align_pow2);
        let pos = self
            .page_pos
            .checked_sub(size)
            .ok_or(AllocError::NoMemory)?
            & !(align - 1);
        if pos < self.byte_pos {
            return Err(AllocError::NoMemory);
        }
        self.page_pos = pos;
        Ok(pos)
    }

    fn dealloc_pages(&mut self, _pos: usize, _num_pages: usize) {}

    fn total_pages(&self) -> usize {
        pages_in_range(self.start, self.end, SIZE)
    }

    fn used_pages(&self) -> usize {
        (self.end - self.page_pos) / SIZE
    }

    fn available_pages(&self) -> usize {
        pages_in_range(self.byte_pos, self.page_pos, SIZE)
    }
}
