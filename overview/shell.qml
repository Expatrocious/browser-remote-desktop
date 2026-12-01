// Show all windows: live thumbnails of every window on every workspace.
// Click (or arrows + Enter) to jump there; Esc or a click on the backdrop closes.
// Runs as its own short-lived Quickshell process: `qs -p shell.qml`. The remote desktop opens it
// from the phone (webvnc.py /api/overview); bind the same command to a key to use it at the desk.
// webvnc.py prefers ~/.config/show-all-windows/shell.qml when that exists (your own copy).
import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import Quickshell.Hyprland

ShellRoot {
  id: shellRoot

  // Theme colors from the current Omarchy theme.
  property color fg: "#e6e6e6"
  property color bg: "#1a1b26"
  property color accent: "#7aa2f7"
  // opened from the phone (remote desktop): tiles as big as the screen allows, for fingers
  readonly property bool touch: Quickshell.env("SHOW_ALL_WINDOWS_TOUCH") === "1"

  FileView {
    path: Quickshell.env("HOME") + "/.local/state/omarchy/current/theme/colors.toml"
    onLoaded: {
      var t = text()
      function pick(key) {
        var m = t.match(new RegExp("^\\s*" + key + "\\s*=\\s*[\"'](#[0-9a-fA-F]{6})", "m"))
        return m ? m[1] : null
      }
      shellRoot.fg = pick("foreground") || shellRoot.fg
      shellRoot.bg = pick("background") || shellRoot.bg
      shellRoot.accent = pick("accent") || shellRoot.accent
    }
  }

  Component.onCompleted: Hyprland.refreshToplevels()

  function addr(t) {
    var a = String(t.address || "")
    return a.indexOf("0x") === 0 ? a : "0x" + a
  }

  function focusAndQuit(t) {
    var a = addr(t)
    if (/^0x[0-9a-f]+$/i.test(a)) {
      // Hyprland 0.56+ (Lua config), then the older syntax: each version ignores the other's
      Hyprland.dispatch('hl.dsp.focus({window = hl.get_window("address:' + a + '")})')
      // focus alone leaves a floating window behind the others: bring it to the front too (12/1)
      Hyprland.dispatch('hl.dsp.window.alter_zorder({ mode = "top", window = hl.get_window("address:' + a + '") })')
      Hyprland.dispatch('focuswindow address:' + a)
      Hyprland.dispatch('alterzorder top,address:' + a)
    }
    Qt.quit()
  }

  // Windows sorted by workspace, special workspaces last.
  property var windows: {
    var list = []
    var vals = Hyprland.toplevels.values
    for (var i = 0; i < vals.length; i++) {
      var t = vals[i]
      if (!t || !t.wayland) continue
      list.push(t)
    }
    list.sort(function(a, b) {
      var wa = a.workspace ? a.workspace.id : 9999, wb = b.workspace ? b.workspace.id : 9999
      if (wa < 0) wa += 100000
      if (wb < 0) wb += 100000
      return wa - wb
    })
    return list
  }

  PanelWindow {
    id: win
    screen: {
      var name = Hyprland.focusedMonitor ? Hyprland.focusedMonitor.name : ""
      for (var i = 0; i < Quickshell.screens.length; i++)
        if (Quickshell.screens[i].name === name) return Quickshell.screens[i]
      return Quickshell.screens[0]
    }
    anchors { top: true; bottom: true; left: true; right: true }
    exclusionMode: ExclusionMode.Ignore
    color: "transparent"
    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.namespace: "show-all-windows"
    WlrLayershell.keyboardFocus: WlrKeyboardFocus.Exclusive

    property int selected: 0

    Rectangle {
      id: backdrop
      anchors.fill: parent
      color: Qt.rgba(0, 0, 0, 0.45)
      opacity: 0
      Component.onCompleted: opacity = 1
      Behavior on opacity { NumberAnimation { duration: 160; easing.type: Easing.OutCubic } }

      MouseArea { anchors.fill: parent; onClicked: Qt.quit() }
    }

    Item {
      id: stage
      anchors.fill: parent
      anchors.margins: 60
      focus: true

      Keys.onEscapePressed: Qt.quit()
      Keys.onReturnPressed: if (shellRoot.windows.length) shellRoot.focusAndQuit(shellRoot.windows[win.selected])
      Keys.onEnterPressed: if (shellRoot.windows.length) shellRoot.focusAndQuit(shellRoot.windows[win.selected])
      Keys.onLeftPressed: win.selected = Math.max(0, win.selected - 1)
      Keys.onRightPressed: win.selected = Math.min(shellRoot.windows.length - 1, win.selected + 1)
      Keys.onUpPressed: win.selected = Math.max(0, win.selected - grid.columns)
      Keys.onDownPressed: win.selected = Math.min(shellRoot.windows.length - 1, win.selected + grid.columns)

      readonly property int count: shellRoot.windows.length
      readonly property int cols: Math.max(1, Math.ceil(Math.sqrt(count * (width / Math.max(1, height)) / 1.6)))
      readonly property int rows: Math.max(1, Math.ceil(count / cols))
      readonly property real gap: 28
      readonly property real cellW: Math.min(shellRoot.touch ? 1200 : 560, (width - gap * (cols - 1)) / cols)
      readonly property real cellH: Math.min(cellW / 1.6 + 34, (height - gap * (rows - 1)) / rows)

      Text {
        anchors.centerIn: parent
        visible: stage.count === 0
        text: "No windows open"
        color: shellRoot.fg
        font.pixelSize: 22
        textFormat: Text.PlainText
      }

      Grid {
        id: grid
        anchors.centerIn: parent
        columns: stage.cols
        spacing: stage.gap

        Repeater {
          model: shellRoot.windows

          Item {
            id: tile
            required property var modelData
            required property int index
            width: stage.cellW
            height: stage.cellH
            readonly property bool hot: win.selected === index

            scale: 0.96
            opacity: 0
            Component.onCompleted: { scale = 1; opacity = 1 }
            Behavior on scale { NumberAnimation { duration: 180; easing.type: Easing.OutCubic } }
            Behavior on opacity { NumberAnimation { duration: 180; easing.type: Easing.OutCubic } }

            Rectangle {
              id: card
              anchors.fill: parent
              radius: 14
              color: Qt.rgba(shellRoot.bg.r, shellRoot.bg.g, shellRoot.bg.b, 0.72)
              border.width: tile.hot ? 2 : 1
              border.color: tile.hot ? shellRoot.accent : Qt.rgba(shellRoot.fg.r, shellRoot.fg.g, shellRoot.fg.b, 0.18)
              Behavior on border.color { ColorAnimation { duration: 120 } }

              ScreencopyView {
                id: thumb
                anchors.top: parent.top
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.bottom: label.top
                anchors.margins: 10
                captureSource: tile.modelData.wayland
                live: true
                paintCursor: false
                constraintSize: Qt.size(width, height)
              }

              Text {
                anchors.centerIn: thumb
                visible: !thumb.hasContent
                text: "…"
                color: shellRoot.fg
                font.pixelSize: 28
                textFormat: Text.PlainText
              }

              Row {
                id: label
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.bottom: parent.bottom
                anchors.margins: 10
                height: 18
                spacing: 8

                Rectangle {
                  height: 18
                  width: wsText.implicitWidth + 12
                  radius: 9
                  color: Qt.rgba(shellRoot.accent.r, shellRoot.accent.g, shellRoot.accent.b, 0.22)
                  Text {
                    id: wsText
                    anchors.centerIn: parent
                    textFormat: Text.PlainText
                    text: {
                      var w = tile.modelData.workspace
                      if (!w) return "?"
                      return w.id < 0 ? "special" : String(w.id)
                    }
                    color: shellRoot.fg
                    font.pixelSize: 11
                    font.bold: true
                  }
                }

                Text {
                  width: label.width - x
                  textFormat: Text.PlainText
                  text: tile.modelData.title || ""
                  elide: Text.ElideRight
                  color: shellRoot.fg
                  font.pixelSize: 13
                  anchors.verticalCenter: parent.verticalCenter
                }
              }
            }

            MouseArea {
              anchors.fill: parent
              hoverEnabled: true
              cursorShape: Qt.PointingHandCursor
              onEntered: win.selected = tile.index
              onClicked: shellRoot.focusAndQuit(tile.modelData)
            }
          }
        }
      }
    }
  }
}
