use crate::core::Rectangle;

#[derive(Debug, Clone, PartialEq)]
pub enum Primitive {
    /// A path filled with some paint.
    Fill {
        /// The path to fill.
        path: tiny_skia::Path,
        /// The paint to use.
        paint: tiny_skia::Paint<'static>,
        /// The fill rule to follow.
        rule: tiny_skia::FillRule,
    },
    /// A path stroked with some paint.
    Stroke {
        /// The path to stroke.
        path: tiny_skia::Path,
        /// The paint to use.
        paint: tiny_skia::Paint<'static>,
        /// The stroke settings.
        stroke: tiny_skia::Stroke,
    },
}

impl Primitive {
    /// A positive-length stroke can have an empty centerline rectangle.
    /// Fills and nonflat strokes intentionally retain their existing bounds.
    pub(crate) fn is_flat_stroke(&self) -> bool {
        match self {
            Primitive::Stroke { path, .. } => {
                let b = path.bounds();
                (b.width() == 0.0 && b.height() > 0.0)
                    || (b.height() == 0.0 && b.width() > 0.0)
            }
            Primitive::Fill { .. } => false,
        }
    }

    /// Returns the visible bounds of the [`Primitive`].
    pub fn visible_bounds(&self) -> Rectangle {
        let bounds = match self {
            Primitive::Fill { path, .. } => path.bounds(),
            Primitive::Stroke { path, .. } => path.bounds(),
        };

        let centerline = Rectangle {
            x: bounds.x(),
            y: bounds.y(),
            width: bounds.width(),
            height: bounds.height(),
        };

        // A flat finite line still paints stroke width, caps and AA. The same
        // nonempty conservative bounds are used for damage and drawing culls.
        // Leave existing nonflat path/fill behavior untouched.
        if self.is_flat_stroke() {
            if let Primitive::Stroke { stroke, .. } = self {
                return centerline.expand((stroke.width * 0.5).max(0.5) + 1.0);
            }
        }
        centerline
    }
}
