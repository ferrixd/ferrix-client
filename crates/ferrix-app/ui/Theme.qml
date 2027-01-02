pragma Singleton

import QtQuick
import "."

// Colors and sizes. A test reads the palettes and checks their contrast.
QtObject {
    id: theme

    readonly property var palettes: ({
        "dark": {
            background: "#101216", sidebar: "#15181E", surface: "#1B1F27", raised: "#252B36",
            border: "#323947", primary: "#FF8044", primaryText: "#16100D", secondary: "#779CFF",
            text: "#F1F3F6", muted: "#A6ADBB", ok: "#45D49A", warning: "#F4BB55", error: "#FF6577",
            names: ["#FF8A80", "#FFB066", "#E6CF5C", "#8FD67A", "#5CD6C0", "#6CC4FF", "#A3A8FF", "#EE9BE3"]
        },
        "oled": {
            background: "#000000", sidebar: "#000000", surface: "#0E1014", raised: "#1B1F27",
            border: "#2B303B", primary: "#FF8044", primaryText: "#16100D", secondary: "#779CFF",
            text: "#F1F3F6", muted: "#A6ADBB", ok: "#45D49A", warning: "#F4BB55", error: "#FF6577",
            names: ["#FF8A80", "#FFB066", "#E6CF5C", "#8FD67A", "#5CD6C0", "#6CC4FF", "#A3A8FF", "#EE9BE3"]
        },
        "light": {
            background: "#F7F8FA", sidebar: "#EEF0F4", surface: "#FFFFFF", raised: "#E5E9F0",
            border: "#CBD1DC", primary: "#B0420F", primaryText: "#FFFFFF", secondary: "#315ECD",
            text: "#191C23", muted: "#596273", ok: "#077049", warning: "#8a5900", error: "#BC2940",
            names: ["#B3261E", "#964B00", "#6F5B00", "#2F6B1F", "#00695C", "#0B5E9E", "#4A4FC4", "#96308A"]
        },
        "high-contrast": {
            background: "#000000", sidebar: "#000000", surface: "#000000", raised: "#1F1F1F",
            border: "#FFFFFF", primary: "#FFD800", primaryText: "#000000", secondary: "#8AB4FF",
            text: "#FFFFFF", muted: "#E6E6E6", ok: "#5CFFB0", warning: "#FFD800", error: "#FF9AA5",
            names: ["#FFB3AD", "#FFC78F", "#FFF08A", "#B6FFA3", "#8FFFEA", "#A6DCFF", "#C9CCFF", "#FFBDF6"]
        }
    })

    readonly property string wanted: Ferrix.settings.interface.theme
    readonly property bool systemIsDark: {
        const window = system.window;
        return window.r + window.g + window.b < 1.5;
    }
    readonly property string name: wanted === "system" ? (systemIsDark ? "dark" : "light") : wanted
    /// The own colors of the person, which a theme for high contrast does not take.
    readonly property var own: {
        if (name === "high-contrast")
            return {};
        const chosen = Ferrix.settings.interface.colors || {};
        if (!Ferrix.settings.mobile.system_colors || !Ferrix.device.accent)
            return chosen;
        return { background: chosen.background, accent: Ferrix.device.accent, links: Ferrix.device.links };
    }
    readonly property bool dark: own.background ? luminance(own.background) < 0.18 : name !== "light"
    readonly property var colors: {
        const base = palettes[own.background ? (dark ? "dark" : "light") : name];
        if (!own.background && !own.accent && !own.links)
            return base;
        const all = Object.assign({}, base);
        if (own.background) {
            const away = dark ? "#FFFFFF" : "#000000";
            all.surface = own.background;
            all.background = mix(own.background, "#000000", dark ? 0.25 : 0.03);
            all.sidebar = mix(own.background, "#000000", dark ? 0.15 : 0.06);
            all.raised = mix(own.background, away, 0.1);
            all.border = mix(own.background, away, 0.22);
        }
        const grounds = [all.surface, all.background, all.sidebar, all.raised];
        for (const key of ["text", "muted", "ok", "warning", "error"])
            all[key] = readable(all[key], grounds);
        all.names = all.names.map(color => readable(color, grounds));
        all.primary = readable(own.accent || all.primary, grounds);
        all.secondary = readable(own.links || all.secondary, grounds);
        all.primaryText = contrast(all.primary, "#FFFFFF") > contrast(all.primary, "#16100D") ? "#FFFFFF" : "#16100D";
        return all;
    }

    // --- colors as `#rrggbb` ---
    function parts(color) {
        return [1, 3, 5].map(at => parseInt(color.slice(at, at + 2), 16));
    }
    function mix(a, b, share) {
        const other = parts(b);
        return "#" + parts(a).map((value, at) => Math.round(value + (other[at] - value) * share).toString(16).padStart(2, "0")).join("");
    }
    function luminance(color) {
        const [r, g, b] = parts(color).map(value => value / 255 <= 0.04045 ? value / 255 / 12.92 : Math.pow((value / 255 + 0.055) / 1.055, 2.4));
        return 0.2126 * r + 0.7152 * g + 0.0722 * b;
    }
    function contrast(a, b) {
        const one = luminance(a), other = luminance(b);
        return (Math.max(one, other) + 0.05) / (Math.min(one, other) + 0.05);
    }
    /// A color as near to this one as can be read on all these.
    function readable(color, grounds) {
        const away = dark ? "#FFFFFF" : "#000000";
        for (let share = 0; share < 1; share += 0.1) {
            const found = mix(color, away, share);
            if (grounds.every(ground => contrast(found, ground) >= 4.5))
                return found;
        }
        return away;
    }

    readonly property color background: colors.background
    readonly property color sidebar: colors.sidebar
    readonly property color surface: colors.surface
    readonly property color raised: colors.raised
    readonly property color border: colors.border
    readonly property color primary: colors.primary
    readonly property color primaryText: colors.primaryText
    readonly property color secondary: colors.secondary
    readonly property color text: colors.text
    readonly property color muted: colors.muted
    readonly property color ok: colors.ok
    readonly property color warning: colors.warning
    readonly property color error: colors.error

    readonly property string layout: Ferrix.settings.interface.layout
    readonly property bool modern: layout === "modern"
    readonly property bool classic: layout === "classic"

    readonly property int fontSize: Ferrix.settings.interface.font_size
    readonly property int small: Math.max(10, Math.round(fontSize * 0.82))
    readonly property int large: Math.round(fontSize * 1.2)
    readonly property int title: Math.round(fontSize * 1.6)
    /// The font of the system with colored emoji.
    readonly property string emoji: ({ "windows": "Segoe UI Emoji", "osx": "Apple Color Emoji", "ios": "Apple Color Emoji" })[Qt.platform.os] || "Noto Color Emoji"
    /// None if the person wants so, here or in the system.
    readonly property int duration: Ferrix.settings.interface.animations && !Ferrix.lessMotion ? 120 : 0

    property SystemPalette system: SystemPalette {}

    function nameColor(index) {
        return colors.names[index];
    }

    function tint(color, strength) {
        return Qt.rgba(color.r, color.g, color.b, strength);
    }
}
