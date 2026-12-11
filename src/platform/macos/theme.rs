use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::AnyThread;
use objc2_app_kit::{
    NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSColor, NSFont,
    NSFontAttributeName, NSFontDescriptorSymbolicTraits, NSFontWeightMedium, NSFontWeightRegular,
    NSForegroundColorAttributeName, NSKernAttributeName, NSLineBreakMode, NSMutableParagraphStyle,
    NSParagraphStyleAttributeName, NSTextAlignment,
};
use objc2_foundation::{NSAttributedString, NSDictionary, NSNumber, NSString};

use crate::core::config::ThemePreference;

/// Cyber-Classical Editorial sRGB palette for AppKit chrome.
pub struct EditorialPalette {
    pub bg_base: Retained<NSColor>,
    pub bg_paper: Retained<NSColor>,
    pub bg_recessed: Retained<NSColor>,
    pub ink_primary: Retained<NSColor>,
    pub ink_muted: Retained<NSColor>,
    pub rule_strong: Retained<NSColor>,
    pub rule_hairline: Retained<NSColor>,
    pub accent_cobalt: Retained<NSColor>,
    pub accent_fg: Retained<NSColor>,
    pub inv_bg: Retained<NSColor>,
    pub inv_fg: Retained<NSColor>,
}

impl EditorialPalette {
    pub fn for_theme(theme: ThemePreference) -> Self {
        match theme {
            ThemePreference::Parchment => Self {
                bg_base: srgb(0xF7F5F0),
                bg_paper: srgb(0xFFFFFF),
                bg_recessed: srgb(0xEDEAE2),
                ink_primary: srgb(0x0A0A0A),
                ink_muted: srgb(0x5A5852),
                rule_strong: srgb(0x0A0A0A),
                rule_hairline: srgb(0xC8C3B8),
                accent_cobalt: srgb(0x0022FF),
                accent_fg: srgb(0xFFFFFF),
                inv_bg: srgb(0x0A0A0A),
                inv_fg: srgb(0xF7F5F0),
            },
            ThemePreference::Obsidian => Self {
                bg_base: srgb(0x08080A),
                bg_paper: srgb(0x101014),
                bg_recessed: srgb(0x141419),
                ink_primary: srgb(0xF5F3EE),
                ink_muted: srgb(0x84848E),
                rule_strong: srgb(0x3A3A44),
                rule_hairline: srgb(0x24242C),
                accent_cobalt: srgb(0x3847FF),
                accent_fg: srgb(0xFFFFFF),
                inv_bg: srgb(0xF5F3EE),
                inv_fg: srgb(0x08080A),
            },
        }
    }
}

pub fn srgb(hex: u32) -> Retained<NSColor> {
    let r = ((hex >> 16) & 0xFF) as f64 / 255.0;
    let g = ((hex >> 8) & 0xFF) as f64 / 255.0;
    let b = (hex & 0xFF) as f64 / 255.0;
    NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, 1.0)
}

pub fn window_appearance(theme: ThemePreference) -> Option<Retained<NSAppearance>> {
    let name = match theme {
        ThemePreference::Parchment => unsafe { NSAppearanceNameAqua },
        ThemePreference::Obsidian => unsafe { NSAppearanceNameDarkAqua },
    };
    NSAppearance::appearanceNamed(name)
}

/// High-contrast Didone display serif (`Bodoni 72` / `Didot`).
pub fn serif_display(size: f64) -> Retained<NSFont> {
    NSFont::fontWithName_size(&NSString::from_str("BodoniSvtyTwoITCTT-Book"), size)
        .or_else(|| NSFont::fontWithName_size(&NSString::from_str("Didot"), size))
        .unwrap_or_else(|| NSFont::systemFontOfSize(size))
}

/// Italic Didone serif (`Bodoni 72 Book Italic` / `Didot Italic`) for suspended tabs & accents.
pub fn serif_italic(size: f64) -> Retained<NSFont> {
    NSFont::fontWithName_size(&NSString::from_str("BodoniSvtyTwoITCTT-BookIta"), size)
        .or_else(|| NSFont::fontWithName_size(&NSString::from_str("Didot-Italic"), size))
        .unwrap_or_else(|| {
            let base = NSFont::systemFontOfSize(size);
            let desc = base
                .fontDescriptor()
                .fontDescriptorWithSymbolicTraits(NSFontDescriptorSymbolicTraits::TraitItalic);
            NSFont::fontWithDescriptor_size(&desc, size).unwrap_or(base)
        })
}

/// Monospace regular font (`Menlo` / SF Mono fallback).
pub fn mono_regular(size: f64) -> Retained<NSFont> {
    NSFont::fontWithName_size(&NSString::from_str("SFMono-Regular"), size)
        .or_else(|| NSFont::fontWithName_size(&NSString::from_str("Menlo-Regular"), size))
        .unwrap_or_else(|| {
            NSFont::monospacedSystemFontOfSize_weight(size, unsafe { NSFontWeightRegular })
        })
}

/// Monospace medium font for uppercase micro-labels and controls.
pub fn mono_medium(size: f64) -> Retained<NSFont> {
    NSFont::fontWithName_size(&NSString::from_str("SFMono-Medium"), size)
        .unwrap_or_else(|| {
            NSFont::monospacedSystemFontOfSize_weight(size, unsafe { NSFontWeightMedium })
        })
}

/// Clean grotesque sans-serif for compact tab titles & body copy.
pub fn sans_regular(size: f64) -> Retained<NSFont> {
    NSFont::systemFontOfSize_weight(size, unsafe { NSFontWeightRegular })
}

/// Clean grotesque medium sans-serif for active tab titles.
pub fn sans_medium(size: f64) -> Retained<NSFont> {
    NSFont::systemFontOfSize_weight(size, unsafe { NSFontWeightMedium })
}

/// Creates a tracked `NSAttributedString` using `NSKernAttributeName` for archival micro-labels.
pub fn tracked_label(
    text: &str,
    font: &NSFont,
    color: &NSColor,
    kern: f64,
) -> Retained<NSAttributedString> {
    tracked_label_aligned(
        text,
        font,
        color,
        kern,
        NSTextAlignment::Left,
        NSLineBreakMode::ByTruncatingTail,
    )
}

/// Creates a tracked `NSAttributedString` with explicit alignment and line-break truncation.
pub fn tracked_label_aligned(
    text: &str,
    font: &NSFont,
    color: &NSColor,
    kern: f64,
    alignment: NSTextAlignment,
    line_break: NSLineBreakMode,
) -> Retained<NSAttributedString> {
    let kern_num = NSNumber::numberWithDouble(kern);
    let para = NSMutableParagraphStyle::new();
    para.setAlignment(alignment);
    para.setLineBreakMode(line_break);

    let font_obj: &AnyObject = font;
    let color_obj: &AnyObject = color;
    let kern_obj: &AnyObject = &kern_num;
    let para_obj: &AnyObject = &para;

    let keys = unsafe {
        [
            NSFontAttributeName,
            NSForegroundColorAttributeName,
            NSKernAttributeName,
            NSParagraphStyleAttributeName,
        ]
    };
    let objs = [font_obj, color_obj, kern_obj, para_obj];
    let attrs = NSDictionary::from_slices(&keys, &objs);

    let ns_text = NSString::from_str(text);
    unsafe {
        NSAttributedString::initWithString_attributes(
            NSAttributedString::alloc(),
            &ns_text,
            Some(&attrs),
        )
    }
}
