use crate::core::Size;
use crate::image::atlas::allocator;

#[derive(Debug)]
pub enum Allocation {
    Partial {
        layer: usize,
        region: allocator::Region,
        atlas_size: u32,
    },
    Full {
        layer: usize,
        size: u32,
    },
    /// A video frame of its own, and for packed YUV how its colours are
    /// written: 1 for BT.709, 2 for the full range.
    Texture(Size<u32>, Option<u8>),
}

impl Allocation {
    pub fn position(&self) -> (u32, u32) {
        match self {
            Allocation::Partial { region, .. } => region.position(),
            Allocation::Full { .. } | Allocation::Texture(..) => (0, 0),
        }
    }

    pub fn size(&self) -> Size<u32> {
        match self {
            Allocation::Partial { region, .. } => region.size(),
            Allocation::Full { size, .. } => Size::new(*size, *size),
            Allocation::Texture(size, _) => *size,
        }
    }

    pub fn padding(&self) -> Size<u32> {
        match self {
            Allocation::Partial { region, .. } => region.padding(),
            Allocation::Full { .. } | Allocation::Texture(..) => Size::new(0, 0),
        }
    }

    pub fn layer(&self) -> usize {
        match self {
            Allocation::Partial { layer, .. } => *layer,
            Allocation::Full { layer, .. } => *layer,
            Allocation::Texture(_, None) => 0,
            // The image shader takes -1 to -4 for a packed YUV texture, by
            // its colours.
            Allocation::Texture(_, Some(colour)) => {
                (u32::MAX - u32::from(*colour & 3)) as usize
            }
        }
    }

    pub fn texture_size(&self) -> Size<u32> {
        match self {
            Allocation::Partial { atlas_size, .. } => Size::new(*atlas_size, *atlas_size),
            Allocation::Full { size, .. } => Size::new(*size, *size),
            Allocation::Texture(size, _) => *size,
        }
    }
}
