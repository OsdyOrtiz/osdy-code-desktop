//! Brand images and additional icons, embedded on top of GPUI Kit's `Assets`.

use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString};

gpui_kit::assets::icon_assets!(
    ExtraIcons,
    [
        Activity,
        CodeXml,
        FilePen,
        Save,
        Wrench,
        Shield,
        Sparkles,
        Flame,
        MessageSquare,
        Braces,
        FileCode,
        FileDiff,
        Files,
        Image,
        Lock,
        Package,
        Funnel,
        OctagonX,
        Columns2,
        Rows2,
        GripHorizontal,
        Pencil,
        Bot,
        Brain,
        // The account chip in the session status bar.
        Building2,
        Command,
        Gauge,
        GitBranch,
        KeyRound,
        Layers,
        ListTodo,
        LogIn,
        LogOut,
        RefreshCw,
        RotateCcwClock,
        Settings,
        ShieldCheck,
        SquareTerminal,
        Trash,
        Unlink,
        Upload,
        Users,
        X,
        Zap,
        Paperclip,
        // Configuration → Water reminder.
        Droplets,
        // Configuration → Osdy Pal.
        PawPrint,
        // Architecture docs and the diagram renderer.
        BookOpen,
        FileText,
        NotebookPen,
        Workflow,
        Download,
        // File tree header and context menu.
        FilePlus,
        FolderPlus,
        FolderInput,
        ArrowUpRight,
        Terminal,
        CopyPlus,
        Scissors,
        ClipboardPaste,
        ChevronsDownUp,
        Diff,
        // Changes and Branches tabs.
        List,
        ListTree,
        Archive,
        Tag,
        Cloud,
        FolderGit,
        GitCommitHorizontal,
        // The Git pane: graph, pull, push, new branch, jump to HEAD, cherry-pick.
        GitGraph,
        ArrowDownToLine,
        ArrowUpFromLine,
        GitBranchPlus,
        LocateFixed,
        Cherry,
        // Profiles: routing models to agents.
        Route,
        // Effort levels (off, minimal, low, high; Brain, Zap and Flame above).
        Moon,
        Feather,
        Leaf,
        BrainCircuit,
        // In-app browser panel.
        Maximize2,
        Minimize2,
        // Device cards and the instance tray.
        Smartphone,
        MonitorSmartphone,
        Power,
        // The music player.
        Music,
        SkipForward,
        Volume2,
        Square,
        // The device panel.
        Apple,
        PanelRight,
        PictureInPicture2,
        // Configuration → Theme: share a theme, import one from a link.
        Share2,
        Link,
        // Generative UI diagrams: node kinds and the toolbar.
        Server,
        Database,
        Monitor,
        SquareFunction,
        StickyNote,
        ZoomIn,
        ZoomOut,
        Scan,
        Send,
        // Generative UI diagrams: groups, box selection and the lock.
        Group,
        Ungroup,
        SquareDashed,
        LockOpen,
        // Generative UI panels: tables, forms, checklists, kanban, charts.
        Table,
        ClipboardList,
        ListChecks,
        SquareKanban,
        ChartColumn,
        GripVertical,
        Circle,
        ListIndentIncrease,
        ListIndentDecrease,
        ArrowUpDown,
        // Generative UI canvas kinds: sequence, state machine, timeline.
        ArrowLeftRight,
        CircleDot,
        ChartGantt,
        Flag,
        // The session's spend beside the send.
        DollarSign,
        // A diff pane's wrap toggle.
        TextWrap,
        // Pinned tabs and pinned generative UI surfaces.
        Pin,
        PinOff,
        // Canvas tabs: tools and the style panel.
        MousePointer2,
        Lasso,
        Hand,
        Pen,
        Highlighter,
        Eraser,
        WandSparkles,
        MoveUpRight,
        Slash,
        Type,
        PenTool,
        Signature,
        Spline,
        Hash,
        // Workspace badges (`workspaces::BadgeIcon`).
        Rocket,
        Gem,
        Crown,
        Coffee,
        Gamepad2,
        FlaskConical,
        Atom,
        Bug,
        Puzzle,
        Cat,
        Camera,
        Film,
        Headphones,
        Compass,
        Mountain,
        Snowflake,
        TreePine,
        Anchor,
        Plane,
        Car,
        House,
        Briefcase,
        Trophy,
        Target,
        Key,
        Ghost,
        Dog,
        Fish,
        Bird
    ]
);

// The icons a diagram element may name (`gentle_core::genui::style::ICONS`,
// kept in step: `genui::look::icon` finds them by path).
gpui_kit::assets::icon_assets!(
    DiagramIcons,
    [
        Activity,
        Archive,
        BookOpen,
        Bot,
        Box,
        Boxes,
        Brain,
        Bug,
        Building,
        Cable,
        Calendar,
        ChartColumn,
        CircleCheck,
        CircleX,
        Clock,
        Cloud,
        CloudCog,
        CloudDownload,
        CloudUpload,
        Code,
        Container,
        Cookie,
        Cpu,
        CreditCard,
        Database,
        DatabaseZap,
        Download,
        Eye,
        File,
        FileText,
        FingerprintPattern,
        Flag,
        Folder,
        Gauge,
        GitBranch,
        GitMerge,
        GitPullRequest,
        Globe,
        GraduationCap,
        Hammer,
        HardDrive,
        Heart,
        Hourglass,
        Image,
        Inbox,
        KeyRound,
        Laptop,
        Layers,
        Lightbulb,
        ListTodo,
        Lock,
        LogIn,
        LogOut,
        Mail,
        MapPin,
        MemoryStick,
        Merge,
        MessageSquare,
        Monitor,
        Network,
        Package,
        Pause,
        Play,
        Plug,
        Puzzle,
        Radio,
        Receipt,
        RefreshCw,
        Repeat,
        Rocket,
        Router,
        Satellite,
        Scale,
        ScanFace,
        Search,
        Send,
        Server,
        ServerCog,
        Settings,
        Shield,
        ShieldCheck,
        ShoppingCart,
        Smartphone,
        Sparkles,
        Split,
        SquareFunction,
        Star,
        Store,
        Table,
        Terminal,
        Timer,
        Trash,
        TriangleAlert,
        Truck,
        Unplug,
        Upload,
        User,
        Users,
        Wallet,
        Warehouse,
        Webhook,
        Wifi,
        Workflow,
        Wrench,
        Zap
    ]
);

pub struct AppAssets;

const BRAND: &[(&str, &[u8])] = &[
    (
        "brand/badge/disc.svg",
        include_bytes!("../../assets/brand/badge/disc.svg"),
    ),
    (
        "brand/badge/blue-fur.svg",
        include_bytes!("../../assets/brand/badge/blue-fur.svg"),
    ),
    (
        "brand/badge/inner-ears.svg",
        include_bytes!("../../assets/brand/badge/inner-ears.svg"),
    ),
    (
        "brand/badge/amber-tuft.svg",
        include_bytes!("../../assets/brand/badge/amber-tuft.svg"),
    ),
    (
        "brand/badge/brows-and-cheeks.svg",
        include_bytes!("../../assets/brand/badge/brows-and-cheeks.svg"),
    ),
    (
        "brand/badge/muzzle.svg",
        include_bytes!("../../assets/brand/badge/muzzle.svg"),
    ),
    (
        "brand/badge/nose.svg",
        include_bytes!("../../assets/brand/badge/nose.svg"),
    ),
    (
        "brand/badge/code-eyes.svg",
        include_bytes!("../../assets/brand/badge/code-eyes.svg"),
    ),
    (
        "brand/badge/eyes-closed-cover.svg",
        include_bytes!("../../assets/brand/badge/eyes-closed-cover.svg"),
    ),
    (
        "brand/badge/eyes-closed-line.svg",
        include_bytes!("../../assets/brand/badge/eyes-closed-line.svg"),
    ),
    (
        "brand/badge/eyes-wink-cover.svg",
        include_bytes!("../../assets/brand/badge/eyes-wink-cover.svg"),
    ),
    (
        "brand/badge/eyes-wink-line.svg",
        include_bytes!("../../assets/brand/badge/eyes-wink-line.svg"),
    ),
    (
        "brand/badge/head.svg",
        include_bytes!("../../assets/brand/badge/head.svg"),
    ),
    (
        "brand/wordmark-osdy.svg",
        include_bytes!("../../assets/brand/wordmark-osdy.svg"),
    ),
    (
        "brand/wordmark-code.svg",
        include_bytes!("../../assets/brand/wordmark-code.svg"),
    ),
    (
        "brand/glyphs/osdy-o.svg",
        include_bytes!("../../assets/brand/glyphs/osdy-o.svg"),
    ),
    (
        "brand/glyphs/osdy-s.svg",
        include_bytes!("../../assets/brand/glyphs/osdy-s.svg"),
    ),
    (
        "brand/glyphs/osdy-d.svg",
        include_bytes!("../../assets/brand/glyphs/osdy-d.svg"),
    ),
    (
        "brand/glyphs/osdy-y.svg",
        include_bytes!("../../assets/brand/glyphs/osdy-y.svg"),
    ),
    (
        "brand/glyphs/code-c.svg",
        include_bytes!("../../assets/brand/glyphs/code-c.svg"),
    ),
    (
        "brand/glyphs/code-o.svg",
        include_bytes!("../../assets/brand/glyphs/code-o.svg"),
    ),
    (
        "brand/glyphs/code-d.svg",
        include_bytes!("../../assets/brand/glyphs/code-d.svg"),
    ),
    (
        "brand/glyphs/code-e.svg",
        include_bytes!("../../assets/brand/glyphs/code-e.svg"),
    ),
    (
        "brand/glyphs/management-a.svg",
        include_bytes!("../../assets/brand/glyphs/management-a.svg"),
    ),
    (
        "brand/glyphs/management-cap-m.svg",
        include_bytes!("../../assets/brand/glyphs/management-cap-m.svg"),
    ),
    (
        "brand/glyphs/management-e.svg",
        include_bytes!("../../assets/brand/glyphs/management-e.svg"),
    ),
    (
        "brand/glyphs/management-g.svg",
        include_bytes!("../../assets/brand/glyphs/management-g.svg"),
    ),
    (
        "brand/glyphs/management-m.svg",
        include_bytes!("../../assets/brand/glyphs/management-m.svg"),
    ),
    (
        "brand/glyphs/management-n.svg",
        include_bytes!("../../assets/brand/glyphs/management-n.svg"),
    ),
    (
        "brand/glyphs/management-t.svg",
        include_bytes!("../../assets/brand/glyphs/management-t.svg"),
    ),
    (
        "brand/glyphs/sql-l.svg",
        include_bytes!("../../assets/brand/glyphs/sql-l.svg"),
    ),
    (
        "brand/glyphs/sql-q.svg",
        include_bytes!("../../assets/brand/glyphs/sql-q.svg"),
    ),
    (
        "brand/glyphs/sql-s.svg",
        include_bytes!("../../assets/brand/glyphs/sql-s.svg"),
    ),
    (
        "brand/cursor.svg",
        include_bytes!("../../assets/brand/cursor.svg"),
    ),
    // Lucide's monitor-smartphone (ISC), which gpui-kit doesn't ship:
    // Configuration › Devices, where phones pair with this computer.
    (
        DEVICES_ICON,
        include_bytes!("../../assets/icons/monitor-smartphone.svg"),
    ),
];

/// The icon of Configuration › Devices (Osdy Code Go and paired phones).
pub const DEVICES_ICON: &str = "icons/monitor-smartphone.svg";

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, bytes)) = BRAND.iter().find(|(name, _)| *name == path) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        if let Some(bytes) = ExtraIcons.load(path)? {
            return Ok(Some(bytes));
        }
        if let Some(bytes) = DiagramIcons.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(ExtraIcons.list(path)?);
        paths.extend(DiagramIcons.list(path)?);
        paths.extend(
            BRAND
                .iter()
                .filter(|(name, _)| name.starts_with(path))
                .map(|(name, _)| SharedString::from(*name)),
        );
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use resvg::usvg::{Options, Tree};

    use super::*;

    #[test]
    fn embedded_banner_assets_decode_and_align() {
        let load = |path| {
            AppAssets
                .load(path)
                .unwrap()
                .unwrap_or_else(|| panic!("missing {path}"))
        };
        let tree = |path| Tree::from_data(&load(path), &Options::default()).unwrap();
        // Every badge layer shares the 384 px canvas so the layers stack in place.
        for (path, _) in BRAND
            .iter()
            .filter(|(path, _)| path.starts_with("brand/badge/"))
        {
            let layer = tree(path);
            assert_eq!(
                (layer.size().width(), layer.size().height()),
                (384., 384.),
                "{path}"
            );
            assert!(
                layer.root().abs_bounding_box().width() > 0.,
                "{path} is empty"
            );
        }
        // Both source words and all glyphs share the cursor's full canvas.
        let osdy = tree("brand/wordmark-osdy.svg");
        let code = tree("brand/wordmark-code.svg");
        let cursor = tree("brand/cursor.svg");
        assert_eq!(osdy.size(), cursor.size());
        assert_eq!(code.size(), cursor.size());
        let code_ink = code.root().abs_bounding_box();
        let cursor_ink = cursor.root().abs_bounding_box();
        assert!(code_ink.width() > cursor_ink.width());
        assert!(code_ink.right() < cursor_ink.left());
        assert!(cursor_ink.right() <= cursor.size().width());

        use resvg::tiny_skia::{Pixmap, Transform};
        for (prefix, original) in [("brand/glyphs/osdy-", osdy), ("brand/glyphs/code-", code)] {
            let mut expected = Pixmap::new(1130, 229).unwrap();
            resvg::render(&original, Transform::identity(), &mut expected.as_mut());
            let mut actual = Pixmap::new(1130, 229).unwrap();
            let mut count = 0;
            for (path, _) in BRAND.iter().filter(|(path, _)| path.starts_with(prefix)) {
                let glyph = tree(path);
                assert_eq!(glyph.size(), cursor.size(), "{path}");
                assert!(
                    glyph.root().abs_bounding_box().width() > 0.,
                    "{path} is empty"
                );
                resvg::render(&glyph, Transform::identity(), &mut actual.as_mut());
                count += 1;
            }
            assert_eq!(count, 4, "{prefix}");
            assert!(
                actual.data() == expected.data(),
                "{prefix} layers must reproduce the original word"
            );
        }
    }

    /// Blinking covers both eyes; winking covers only the left one.
    #[test]
    fn eye_layers_rasterize_only_the_intended_strokes() {
        use resvg::tiny_skia::{Pixmap, Transform};

        let alpha = |path, x: usize, y: usize| {
            let bytes = AppAssets.load(path).unwrap().unwrap();
            let tree = Tree::from_data(&bytes, &Options::default()).unwrap();
            let mut image = Pixmap::new(384, 384).unwrap();
            resvg::render(&tree, Transform::identity(), &mut image.as_mut());
            image.data()[4 * (384 * y + x) + 3]
        };

        for (path, x, y, right_x, right_alpha) in [
            ("brand/badge/eyes-closed-cover.svg", 134, 213, 249, 255),
            ("brand/badge/eyes-closed-line.svg", 145, 213, 238, 255),
            ("brand/badge/eyes-wink-cover.svg", 134, 213, 249, 0),
            ("brand/badge/eyes-wink-line.svg", 145, 219, 238, 0),
        ] {
            assert_eq!(alpha(path, x, y), 255, "{path}: left eye");
            assert_eq!(alpha(path, right_x, y), right_alpha, "{path}: right eye");
        }
    }

    /// The head under the loose raccoon is as wide as all its layers and six
    /// units more, so that none of them touches the ground.
    #[test]
    fn the_head_stands_out_six_units_from_every_layer() {
        use resvg::tiny_skia::{Pixmap, Transform};

        let ink = |path: &str| {
            let bytes = AppAssets.load(path).unwrap().unwrap();
            let tree = Tree::from_data(&bytes, &Options::default()).unwrap();
            let mut image = Pixmap::new(384, 384).unwrap();
            resvg::render(&tree, Transform::identity(), &mut image.as_mut());
            image
        };
        let head = ink("brand/badge/head.svg");
        let covers = |x: i32, y: i32| head.pixel(x as u32, y as u32).unwrap().alpha() == 255;
        for layer in [
            "blue-fur",
            "inner-ears",
            "amber-tuft",
            "brows-and-cheeks",
            "muzzle",
            "nose",
            "code-eyes",
        ] {
            let image = ink(&format!("brand/badge/{layer}.svg"));
            for (i, pixel) in image.pixels().iter().enumerate() {
                let (x, y) = (i as i32 % 384, i as i32 / 384);
                if pixel.alpha() == 255 {
                    for (dx, dy) in [(-5, 0), (5, 0), (0, -5), (0, 5)] {
                        assert!(covers(x + dx, y + dy), "{layer} at {x}, {y}");
                    }
                }
            }
        }
        let left = (0..384).find(|&x| (0..384).any(|y| head.pixel(x, y).unwrap().alpha() > 0));
        assert!(left.is_some_and(|x| x > 60), "no more than the contour");
    }

    /// Every icon a workspace badge offers is embedded: the picker draws
    /// nothing for one that isn't.
    #[test]
    fn osdy_pal_icon_is_embedded() {
        let path = gpui_kit::assets::IconName::PawPrint.path();
        let bytes = AppAssets
            .load(path.as_ref())
            .unwrap()
            .expect("PawPrint SVG");
        assert!(Tree::from_data(&bytes, &Options::default()).is_ok());
    }

    #[test]
    fn every_badge_icon_is_embedded() {
        let missing: Vec<_> = crate::features::workspaces::BadgeIcon::ALL
            .into_iter()
            .filter(|icon| {
                AppAssets
                    .load(icon.icon().path().as_ref())
                    .ok()
                    .flatten()
                    .is_none()
            })
            .map(|icon| icon.label())
            .collect();
        assert!(missing.is_empty(), "not embedded: {missing:?}");
    }
}
