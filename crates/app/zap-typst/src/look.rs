use std::hash::{Hash, Hasher};

use typst::layout::{Frame, FrameItem};

/// What can be seen of a frame. The hash of a [`Frame`] itself also has the places in the source, which are numbered
/// anew in every process and after every edit.
pub struct Look<'a>(pub &'a Frame);

impl Hash for Look<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.size().hash(state);
        for (at, item) in self.0.items() {
            let shown = !matches!(item, FrameItem::Link(..) | FrameItem::Tag(_));
            if shown {
                at.hash(state);
                std::mem::discriminant(item).hash(state);
            }
            match item {
                FrameItem::Group(group) => {
                    group.transform.hash(state);
                    group.clip.hash(state);
                    Look(&group.frame).hash(state);
                }
                FrameItem::Text(text) => {
                    text.font.hash(state);
                    text.size.hash(state);
                    text.fill.hash(state);
                    text.stroke.hash(state);
                    text.glyphs.len().hash(state);
                    for glyph in &text.glyphs {
                        glyph.id.hash(state);
                        (glyph.x_advance, glyph.x_offset).hash(state);
                        (glyph.y_advance, glyph.y_offset).hash(state);
                    }
                }
                FrameItem::Shape(shape, _) => shape.hash(state),
                FrameItem::Image(image, size, _) => {
                    image.hash(state);
                    size.hash(state);
                }
                FrameItem::Link(..) | FrameItem::Tag(_) => {}
            }
        }
        // Without an end the items after a group would look like items in it.
        u8::MAX.hash(state);
    }
}
