//! Responsive layout of the Agents screen, keyed to its panel width at 100% UI size.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    #[default]
    Wide,
    StackedModel,
    Drawer,
    Compact,
}

impl Layout {
    pub fn for_width(width: f32) -> Self {
        if width < 600. {
            Self::Compact
        } else if width < 900. {
            Self::Drawer
        } else if width <= 1000. {
            Self::StackedModel
        } else {
            Self::Wide
        }
    }

    pub fn detail_overlays_list(self) -> bool {
        matches!(self, Self::Drawer | Self::Compact)
    }
}

#[cfg(test)]
mod tests {
    use super::Layout;

    #[test]
    fn modal_width_selects_layout_at_each_breakpoint() {
        for (width, expected) in [
            (1000.1, Layout::Wide),
            (1000., Layout::StackedModel),
            (900., Layout::StackedModel),
            (899.9, Layout::Drawer),
            (600., Layout::Drawer),
            (599.9, Layout::Compact),
        ] {
            assert_eq!(Layout::for_width(width), expected, "modal width {width}");
        }
    }
}
