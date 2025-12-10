/***************************************************************************************************
* File Name:        lib.rs
* File Developer:   Zhenguo LIU
* Last Modified:    2025-06-09
*
* The copyright information of this software can be found in the file LICENSE.
*
**************************************************************************************************/

use pagemap::{MemoryRegion, PageMap, PageMapError};

pub struct VirtToPhysPagemap {
    pub pid: u64,
    pagemap: PageMap,
    page_size: u64,
}

impl Default for VirtToPhysPagemap {
    fn default() -> Self {
        let pid = std::process::id() as u64;
        let pagemap = PageMap::new(pid).unwrap();
        let page_size = pagemap::page_size().unwrap();
        println!("The pid is {}", pid);
        Self {
            pid,
            pagemap,
            page_size,
        }
    }
}

impl VirtToPhysPagemap {
    pub fn virtual_to_physical(&mut self, vaddr: u64) -> Result<u64, PageMapError> {
        let base = vaddr / self.page_size * self.page_size;
        let vma = MemoryRegion::from((base, base + self.page_size));
        let pagemap_entires = self.pagemap.pagemap_region(&vma)?;

        if let Some(entry) = pagemap_entires.first() {
            let paddr = entry.pfn().unwrap() * self.page_size + vaddr % self.page_size;
            Ok(paddr)
        } else {
            Err(PageMapError::PageNotPresent)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pagemap_enquiry_works() {
        let mut v2p = VirtToPhysPagemap::default();
        let ptr = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                pagemap::page_size().unwrap() as usize,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        /* write something to make page allocated */
        unsafe { libc::memset(ptr, 0xff, pagemap::page_size().unwrap() as usize) };

        let result = v2p.virtual_to_physical(ptr as u64);
        assert!(result.is_ok());
    }
}
