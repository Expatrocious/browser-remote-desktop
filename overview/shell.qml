// Show all windows, and switch workspaces while it is open (Mission Control).
// A strip at the top: All, then this monitor's numbers (1-5, the same as the bar), then +.
// Click a number, scroll, or press 1-5 to switch and see that workspace's windows.
// Drag a window onto a number to move it there, or onto + to make a new workspace.
// Click a window (or arrows + Enter) to jump there. Esc or a backdrop click closes.
// Runs as its own short-lived Quickshell process: `qs -p shell.qml`. The remote desktop opens it
// from the phone (webvnc.py /api/overview). webvnc.py prefers ~/.config/show-all-windows/shell.qml
// when that exists (your own copy).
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
  // opened from the phone (remote desktop): tiles and chips big enough for fingers
  readonly property bool touch: Quickshell.env("SHOW_ALL_WINDOWS_TOUCH") === "1"

  // -1 shows every window. A positive id shows that workspace and is where we switched.
  property int viewId: -1
  property bool picked: false
  property var blocks: ({})
  property bool dragging: false
  property string dragAddress: ""
  property string dragTitle: ""
  property real dragX: 0
  property real dragY: 0
  // Workspace under the drag, or -2 for the new-workspace chip. -1 is nowhere.
  property int hoverId: -1

  readonly property string monitorName: Hyprland.focusedMonitor ? Hyprland.focusedMonitor.name : ""
  readonly property int currentId: Hyprland.focusedWorkspace ? Hyprland.focusedWorkspace.id : -1
  readonly property int slots: 10

  readonly property int block: {
    var saved = shellRoot.blocks[shellRoot.monitorName]
    if (saved !== undefined && !isNaN(saved)) return saved
    return shellRoot.currentId > 0 ? shellRoot.blockOf(shellRoot.currentId) : 0
  }

  // Read inside the binding so the strip updates when workspaces change.
  readonly property var spaceIds: {
    var _n = Hyprland.workspaces.values.length
    var _b = shellRoot.block
    var _m = shellRoot.monitorName
    return shellRoot.workspaceIds()
  }

  FileView {
    path: Quickshell.env("HOME") + "/.local/state/omarchy/current/theme/colors.toml"
    onLoaded: {
      var t = text()
      function pick(key) {
        var m = t.match(new RegExp("^\\s*" + key + "\\s*=\\s*[\\\"'](#[0-9a-fA-F]{6})", "m"))
        return m ? m[1] : null
      }
      shellRoot.fg = pick("foreground") || shellRoot.fg
      shellRoot.bg = pick("background") || shellRoot.bg
      shellRoot.accent = pick("accent") || shellRoot.accent
    }
  }

  FileView {
    path: (Quickshell.env("XDG_STATE_HOME") || Quickshell.env("HOME") + "/.local/state") + "/omarchy/monitor-workspaces"
    watchChanges: true
    printErrors: false
    onFileChanged: reload()
    onLoaded: shellRoot.readBlocks(text())
    onLoadFailed: shellRoot.readBlocks("")
  }

  Component.onCompleted: {
    Hyprland.refreshToplevels()
    Hyprland.refreshWorkspaces()
    shellRoot.adoptCurrent()
  }

  onCurrentIdChanged: shellRoot.adoptCurrent()

  function readBlocks(text) {
    var next = {}
    var lines = String(text || "").split("\n")
    for (var i = 0; i < lines.length; i++) {
      var fields = lines[i].split("\t")
      if (fields.length >= 3 && fields[1] !== "") next[fields[1]] = parseInt(fields[0], 10)
    }
    shellRoot.blocks = next
  }

  function blockOf(id) { return Math.floor((id - 1) / shellRoot.slots) }
  function slotOf(id) { return (id - 1) % shellRoot.slots + 1 }

  function linChan(v) {
    return v <= 0.04045 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4)
  }

  // Dark ink on a bright accent (Tiger orange), light ink on a dark one.
  function ink(c) {
    var y = 0.2126 * shellRoot.linChan(c.r) + 0.7152 * shellRoot.linChan(c.g) + 0.0722 * shellRoot.linChan(c.b)
    return y > 0.18 ? "#0a0a0a" : "#ededed"
  }

  function slotLabel(id) {
    var slot = shellRoot.slotOf(id)
    return slot === shellRoot.slots ? "0" : String(slot)
  }

  function workspaceLabel(w) {
    if (!w) return "?"
    if (w.id < 0) return "special"
    if (shellRoot.blockOf(w.id) === shellRoot.block) return shellRoot.slotLabel(w.id)
    return String(w.id)
  }

  function viewCaption() {
    if (shellRoot.dragging) {
      if (shellRoot.hoverId === -2) return "Drop to make a new workspace"
      if (shellRoot.hoverId > 0) {
        var hot = shellRoot.blockOf(shellRoot.hoverId) === shellRoot.block
          ? shellRoot.slotLabel(shellRoot.hoverId) : String(shellRoot.hoverId)
        return "Drop on workspace " + hot
      }
      return "Drag onto a workspace, or + for a new one"
    }
    if (shellRoot.viewId < 0) return "All windows. Drag a window onto a number to move it."
    var label = shellRoot.blockOf(shellRoot.viewId) === shellRoot.block
      ? shellRoot.slotLabel(shellRoot.viewId) : String(shellRoot.viewId)
    return "Workspace " + label + ". Drag a window onto a number, or scroll to switch."
  }

  // This monitor's 1-5 always, then any later ones that exist, then guests.
  function workspaceIds() {
    var base = shellRoot.block * shellRoot.slots
    var ids = [base + 1, base + 2, base + 3, base + 4, base + 5]
    var guests = []
    var values = Hyprland.workspaces.values
    for (var i = 0; i < values.length; i++) {
      var ws = values[i]
      if (!ws || ws.id <= 0) continue
      if (shellRoot.blockOf(ws.id) === shellRoot.block) {
        if (ids.indexOf(ws.id) === -1) ids.push(ws.id)
      } else if (ws.monitor && ws.monitor.name === shellRoot.monitorName) {
        guests.push(ws.id)
      }
    }
    ids.sort(function(a, b) { return a - b })
    guests.sort(function(a, b) { return a - b })
    return ids.concat(guests)
  }

  function isFirstGuest(index) {
    var ids = shellRoot.spaceIds
    if (!ids || index <= 0 || index >= ids.length) return false
    return shellRoot.blockOf(ids[index]) !== shellRoot.block && shellRoot.blockOf(ids[index - 1]) === shellRoot.block
  }

  function windowCount(id) {
    var n = 0
    var vals = Hyprland.toplevels.values
    for (var i = 0; i < vals.length; i++) {
      var t = vals[i]
      if (t && t.workspace && t.workspace.id === id) n++
    }
    return n
  }

  function adoptCurrent() {
    if (shellRoot.picked) return
    if (shellRoot.currentId > 0) shellRoot.viewId = shellRoot.currentId
  }

  function showAll() {
    shellRoot.picked = true
    shellRoot.viewId = -1
  }

  function focusSpace(id) {
    id = parseInt(id, 10)
    if (!isFinite(id) || id <= 0) return
    shellRoot.picked = true
    shellRoot.viewId = id
    var name = String(shellRoot.monitorName).replace(/[^A-Za-z0-9_-]/g, "")
    var slot = shellRoot.slotOf(id)
    if (shellRoot.blockOf(id) === shellRoot.block && name && slot >= 1 && slot <= shellRoot.slots) {
      Hyprland.dispatch("o.workspaces.focus(" + slot + ", \"" + name + "\")")
    } else {
      Hyprland.dispatch("hl.dsp.focus({ workspace = \"" + id + "\" })")
    }
  }

  function stepSpace(dir) {
    var ids = shellRoot.spaceIds
    if (!ids || !ids.length) return
    var current = shellRoot.viewId > 0 ? shellRoot.viewId : shellRoot.currentId
    var index = -1
    for (var i = 0; i < ids.length; i++) if (ids[i] === current) index = i
    if (index < 0) index = 0
    var next = index + dir
    if (next < 0 || next >= ids.length) return
    shellRoot.focusSpace(ids[next])
  }

  function turn(wheel) {
    if (shellRoot.dragging) {
      wheel.accepted = true
      return
    }
    var dy = wheel.angleDelta.y
    var dx = wheel.angleDelta.x
    var delta = dy !== 0 ? dy : dx
    if (delta > 0) shellRoot.stepSpace(-1)
    else if (delta < 0) shellRoot.stepSpace(1)
    wheel.accepted = true
  }

  // The next slot that is not already on the strip, within this monitor's ten.
  function newWorkspaceId() {
    var ids = shellRoot.spaceIds
    var last = shellRoot.block * shellRoot.slots
    if (ids) {
      for (var i = 0; i < ids.length; i++) {
        if (shellRoot.blockOf(ids[i]) === shellRoot.block && ids[i] > last) last = ids[i]
      }
    }
    var next = last + 1
    if (next <= shellRoot.block * shellRoot.slots + shellRoot.slots) return next
    for (var id = shellRoot.block * shellRoot.slots + 1; id <= shellRoot.block * shellRoot.slots + shellRoot.slots; id++) {
      var found = false
      if (ids) for (var j = 0; j < ids.length; j++) if (ids[j] === id) found = true
      if (!found) return id
    }
    return -1
  }

  function workspaceById(id) {
    var values = Hyprland.workspaces.values
    for (var i = 0; i < values.length; i++) {
      if (values[i] && values[i].id === id) return values[i]
    }
    return null
  }

  function windowWorkspaceId(address) {
    var vals = Hyprland.toplevels.values
    for (var i = 0; i < vals.length; i++) {
      var t = vals[i]
      if (t && shellRoot.addr(t) === address && t.workspace) return t.workspace.id
    }
    return -1
  }

  function cleanTitle(value) {
    return String(value || "Window").replace(/[<>&]/g, "").substring(0, 80)
  }

  function armDrag(t, x, y) {
    shellRoot.dragAddress = shellRoot.addr(t)
    shellRoot.dragTitle = shellRoot.cleanTitle(t ? t.title : "")
    shellRoot.dragX = x
    shellRoot.dragY = y
    shellRoot.hoverId = -1
    shellRoot.dragging = false
  }

  function updateDrag(x, y) {
    shellRoot.dragging = true
    shellRoot.dragX = x
    shellRoot.dragY = y
    shellRoot.hoverId = -1
    if (!chipRow) return
    var local = chipRow.mapFromItem(surface, x, y)
    var child = chipRow.childAt(local.x, local.y)
    if (child && child.acceptsDrop) shellRoot.hoverId = child.workspaceId
  }

  function moveWindow(address, id) {
    if (!/^0x[0-9a-f]+$/i.test(address)) return
    id = parseInt(id, 10)
    if (!isFinite(id) || id <= 0 || id > 9999) return
    if (shellRoot.windowWorkspaceId(address) === id) return
    var name = String(shellRoot.monitorName).replace(/[^A-Za-z0-9_-]/g, "")
    var ws = shellRoot.workspaceById(id)
    if (ws && ws.monitor && ws.monitor.name && name && ws.monitor.name !== shellRoot.monitorName) {
      Hyprland.dispatch("hl.dsp.workspace.move({ workspace = \"" + id + "\", monitor = \"" + name + "\" })")
    }
    Hyprland.dispatch("hl.dsp.window.move({ workspace = \"" + id + "\", follow = false, window = \"address:" + address + "\" })")
    Hyprland.refreshWorkspaces()
    Hyprland.refreshToplevels()
  }

  function finishDrag() {
    if (!shellRoot.dragging) return
    var id = shellRoot.hoverId
    if (id === -2) id = shellRoot.newWorkspaceId()
    if (id > 0 && shellRoot.dragAddress) shellRoot.moveWindow(shellRoot.dragAddress, id)
  }

  function endDrag() {
    shellRoot.dragging = false
    shellRoot.dragAddress = ""
    shellRoot.dragTitle = ""
    shellRoot.hoverId = -1
  }

  function addr(t) {
    var a = String(t.address || "")
    return a.indexOf("0x") === 0 ? a : "0x" + a
  }

  function focusAndQuit(t) {
    var a = addr(t)
    if (/^0x[0-9a-f]+$/i.test(a)) {
      Hyprland.dispatch('hl.dsp.focus({window = hl.get_window("address:' + a + '")})')
      // focus alone leaves a floating window behind the others: bring it to the front too (12/1)
      Hyprland.dispatch('hl.dsp.window.alter_zorder({ mode = "top", window = hl.get_window("address:' + a + '") })')
    }
    Qt.quit()
  }

  // Windows of the workspace on the strip, or every window when All is selected.
  property var windows: {
    var list = []
    var want = shellRoot.viewId
    var vals = Hyprland.toplevels.values
    for (var i = 0; i < vals.length; i++) {
      var t = vals[i]
      if (!t || !t.wayland) continue
      if (want >= 0) {
        var wid = t.workspace ? t.workspace.id : -9999
        if (wid !== want) continue
      }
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

  component SpaceChip: Item {
    id: chip
    property string label: ""
    property bool selected: false
    property bool here: false
    property bool busy: false
    property int leftPad: 0
    property int workspaceId: -1
    property bool acceptsDrop: false
    readonly property bool dropHot: acceptsDrop && shellRoot.dragging && shellRoot.hoverId === workspaceId
    signal picked()

    width: face.width + leftPad
    height: face.height

    Rectangle {
      id: face
      x: chip.leftPad
      width: Math.max(shellRoot.touch ? 48 : 36, labelText.implicitWidth + (shellRoot.touch ? 22 : 16))
      height: shellRoot.touch ? 44 : 32
      radius: 10
      color: chip.selected ? shellRoot.accent : (chip.dropHot ? Qt.rgba(shellRoot.accent.r, shellRoot.accent.g, shellRoot.accent.b, 0.45) : Qt.rgba(shellRoot.fg.r, shellRoot.fg.g, shellRoot.fg.b, 0.08))
      border.width: (chip.here || chip.dropHot) ? 2 : 1
      border.color: (chip.selected || chip.here || chip.dropHot) ? shellRoot.accent : Qt.rgba(shellRoot.fg.r, shellRoot.fg.g, shellRoot.fg.b, 0.18)

      Text {
        id: labelText
        anchors.centerIn: parent
        text: chip.label
        textFormat: Text.PlainText
        color: chip.selected ? shellRoot.ink(shellRoot.accent) : shellRoot.fg
        font.pixelSize: shellRoot.touch ? 16 : 13
        font.bold: chip.selected || chip.here
      }

      Rectangle {
        visible: chip.busy && !chip.selected
        width: 8
        height: 2
        radius: 1
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.bottom: parent.bottom
        anchors.bottomMargin: 3
        color: shellRoot.accent
      }

      MouseArea {
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: chip.picked()
        onWheel: function(wheel) { shellRoot.turn(wheel) }
      }
    }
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

    Item {
      id: surface
      anchors.fill: parent
      z: 50

      Rectangle {
        id: ghost
        visible: shellRoot.dragging
        width: shellRoot.touch ? 280 : 220
        height: shellRoot.touch ? 64 : 52
        x: Math.max(8, Math.min(shellRoot.dragX - width / 2, parent.width - width - 8))
        y: Math.max(8, Math.min(shellRoot.dragY - height / 2, parent.height - height - 8))
        radius: 12
        color: Qt.rgba(shellRoot.bg.r, shellRoot.bg.g, shellRoot.bg.b, 0.94)
        border.width: 2
        border.color: shellRoot.hoverId === -1 ? shellRoot.fg : shellRoot.accent

        Text {
          anchors.fill: parent
          anchors.margins: 12
          text: shellRoot.dragTitle
          textFormat: Text.PlainText
          elide: Text.ElideRight
          color: shellRoot.fg
          font.pixelSize: shellRoot.touch ? 16 : 14
          verticalAlignment: Text.AlignVCenter
        }
      }
    }

    Connections {
      target: shellRoot
      function onViewIdChanged() { win.selected = 0 }
      function onWindowsChanged() {
        if (win.selected >= shellRoot.windows.length)
          win.selected = Math.max(0, shellRoot.windows.length - 1)
      }
    }

    Rectangle {
      id: backdrop
      anchors.fill: parent
      color: Qt.rgba(0, 0, 0, 0.45)
      opacity: 0
      Component.onCompleted: opacity = 1
      Behavior on opacity { NumberAnimation { duration: 160; easing.type: Easing.OutCubic } }

      MouseArea {
        anchors.fill: parent
        onClicked: Qt.quit()
        onWheel: function(wheel) { shellRoot.turn(wheel) }
      }
    }

    Item {
      id: stage
      anchors.fill: parent
      anchors.margins: shellRoot.touch ? 24 : 36
      focus: true

      Keys.onEscapePressed: Qt.quit()
      Keys.onReturnPressed: if (shellRoot.windows.length) shellRoot.focusAndQuit(shellRoot.windows[win.selected])
      Keys.onEnterPressed: if (shellRoot.windows.length) shellRoot.focusAndQuit(shellRoot.windows[win.selected])
      Keys.onLeftPressed: win.selected = Math.max(0, win.selected - 1)
      Keys.onRightPressed: win.selected = Math.min(Math.max(0, shellRoot.windows.length - 1), win.selected + 1)
      Keys.onUpPressed: win.selected = Math.max(0, win.selected - grid.columns)
      Keys.onDownPressed: win.selected = Math.min(Math.max(0, shellRoot.windows.length - 1), win.selected + grid.columns)
      Keys.onPressed: function(event) {
        if (event.key >= Qt.Key_1 && event.key <= Qt.Key_9) {
          shellRoot.focusSpace(shellRoot.block * shellRoot.slots + (event.key - Qt.Key_1 + 1))
          event.accepted = true
          return
        }
        if (event.key === Qt.Key_0) {
          shellRoot.focusSpace(shellRoot.block * shellRoot.slots + shellRoot.slots)
          event.accepted = true
          return
        }
        if (event.key === Qt.Key_A) {
          shellRoot.showAll()
          event.accepted = true
          return
        }
        var ctrl = event.modifiers & Qt.ControlModifier
        if (ctrl && event.key === Qt.Key_Left) { shellRoot.stepSpace(-1); event.accepted = true }
        else if (ctrl && event.key === Qt.Key_Right) { shellRoot.stepSpace(1); event.accepted = true }
      }

      Column {
        id: strip
        anchors.top: parent.top
        anchors.left: parent.left
        anchors.right: parent.right
        spacing: 8

        Row {
          id: chipRow
          anchors.horizontalCenter: parent.horizontalCenter
          spacing: shellRoot.touch ? 10 : 8

          SpaceChip {
            label: "All"
            selected: shellRoot.viewId < 0
            onPicked: shellRoot.showAll()
          }

          Repeater {
            model: shellRoot.spaceIds

            SpaceChip {
              required property int modelData
              required property int index
              label: shellRoot.slotLabel(modelData)
              selected: shellRoot.viewId === modelData
              here: shellRoot.currentId === modelData && shellRoot.viewId !== modelData
              busy: shellRoot.windowCount(modelData) > 0
              leftPad: shellRoot.isFirstGuest(index) ? 16 : 0
              acceptsDrop: true
              workspaceId: modelData
              onPicked: shellRoot.focusSpace(modelData)
            }
          }

          SpaceChip {
            label: "+"
            acceptsDrop: true
            workspaceId: -2
            visible: shellRoot.newWorkspaceId() > 0
            onPicked: {
              var id = shellRoot.newWorkspaceId()
              if (id > 0) shellRoot.focusSpace(id)
            }
          }
        }

        Text {
          width: strip.width
          horizontalAlignment: Text.AlignHCenter
          text: shellRoot.viewCaption()
          textFormat: Text.PlainText
          color: Qt.rgba(shellRoot.fg.r, shellRoot.fg.g, shellRoot.fg.b, 0.55)
          font.pixelSize: shellRoot.touch ? 14 : 12
          elide: Text.ElideRight
        }
      }

      Item {
        id: gridHost
        anchors.top: strip.bottom
        anchors.topMargin: 16
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom

        readonly property int count: shellRoot.windows.length
        readonly property int cols: Math.max(1, Math.ceil(Math.sqrt(count * (width / Math.max(1, height)) / 1.6)))
        readonly property int rows: Math.max(1, Math.ceil(count / cols))
        readonly property real gap: shellRoot.touch ? 20 : 28
        readonly property real cellW: Math.min(shellRoot.touch ? 1200 : 560, (width - gap * (cols - 1)) / cols)
        readonly property real cellH: Math.min(cellW / 1.6 + 34, (height - gap * (rows - 1)) / rows)

        Text {
          anchors.centerIn: parent
          visible: gridHost.count === 0
          text: shellRoot.viewId < 0 ? "No windows open" : "No windows on this workspace"
          color: shellRoot.fg
          font.pixelSize: 22
          textFormat: Text.PlainText
        }

        Grid {
          id: grid
          anchors.centerIn: parent
          columns: gridHost.cols
          spacing: gridHost.gap

          Repeater {
            model: shellRoot.windows

            Item {
              id: tile
              required property var modelData
              required property int index
              width: gridHost.cellW
              height: gridHost.cellH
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
                      text: shellRoot.workspaceLabel(tile.modelData.workspace)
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
                id: tileMouse
                anchors.fill: parent
                hoverEnabled: true
                preventStealing: true
                cursorShape: shellRoot.dragging ? Qt.ClosedHandCursor : Qt.PointingHandCursor
                property real pressX: 0
                property real pressY: 0
                property bool dragged: false
                onEntered: win.selected = tile.index
                onPressed: function(mouse) {
                  pressX = mouse.x
                  pressY = mouse.y
                  dragged = false
                  var p = tile.mapToItem(surface, mouse.x, mouse.y)
                  shellRoot.armDrag(tile.modelData, p.x, p.y)
                }
                onPositionChanged: function(mouse) {
                  if (!pressed) return
                  var dx = mouse.x - pressX
                  var dy = mouse.y - pressY
                  var threshold = shellRoot.touch ? 16 : 12
                  if (!dragged && (dx * dx + dy * dy) > threshold * threshold) dragged = true
                  if (dragged) {
                    var p = tile.mapToItem(surface, mouse.x, mouse.y)
                    shellRoot.updateDrag(p.x, p.y)
                  }
                }
                onReleased: function(mouse) {
                  if (dragged) {
                    var p = tile.mapToItem(surface, mouse.x, mouse.y)
                    shellRoot.updateDrag(p.x, p.y)
                    shellRoot.finishDrag()
                  } else {
                    shellRoot.focusAndQuit(tile.modelData)
                  }
                  shellRoot.endDrag()
                }
                onCanceled: shellRoot.endDrag()
                onWheel: function(wheel) { shellRoot.turn(wheel) }
              }

              Rectangle {
                anchors.fill: parent
                radius: 14
                color: "#000000"
                opacity: shellRoot.dragging && shellRoot.dragAddress === shellRoot.addr(tile.modelData) ? 0.4 : 0
              }
            }
          }
        }
      }
    }
  }
}
