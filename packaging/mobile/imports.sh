#!/bin/sh
# What Ferrix does not use, Qt would pack as well: this stands in for its
# qmlimportscanner, and leaves that out of what the tool finds. CMakeLists.txt
# writes the path of the real one into the copy that is called.
#
# - Ferrix has a look of its own, upon the style Basic.
# - Qt.labs.platform is for the icon in the bar of a desktop, and brings all of
#   Qt Widgets with it.
set -eu
export LC_ALL=C.UTF-8
found=$("@scanner@" "$@")
printf '%s\n' "$found" | awk '
    # Every module is an object of its own, indented by four.
    /^    \{/ { module = ""; inside = 1 }
    inside { module = module $0 "\n" }
    /^    \}/ {
        inside = 0
        sub(/,?\n$/, "", module)
        if (module !~ /"name": "(QtQuick\.Controls\.(Fusion|Imagine|Material|Universal|FluentWinUI3)|Qt\.labs\.platform)[."]/)
            modules[++count] = module
    }
    END {
        print "["
        for (at = 1; at <= count; at++)
            print modules[at] (at < count ? "," : "")
        print "]"
    }'
