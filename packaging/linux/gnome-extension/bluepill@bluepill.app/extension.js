import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import St from 'gi://St';
import Cairo from 'gi://cairo';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as PanelMenu from 'resource:///org/gnome/shell/ui/panelMenu.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';
import { Slider } from 'resource:///org/gnome/shell/ui/slider.js';
import { Extension } from 'resource:///org/gnome/shell/extensions/extension.js';

const POLL_SECONDS = 30;

function batteryRgb(pct, connected) {
    if (!connected)
        return [0.58, 0.64, 0.72]; // slate
    if (pct >= 50)
        return [0.20, 0.83, 0.60]; // emerald
    if (pct >= 20)
        return [0.98, 0.75, 0.14]; // amber
    return [0.97, 0.44, 0.44];     // coral red
}

function batteryClass(pct, connected) {
    if (!connected)
        return 'bluepill-pct-off';
    if (pct >= 50)
        return 'bluepill-pct-high';
    if (pct >= 20)
        return 'bluepill-pct-mid';
    return 'bluepill-pct-low';
}

function kindGlyph(kind) {
    switch (kind) {
    case 'Headset':
        return '🎧';
    case 'Mouse':
        return '🖱';
    case 'Keyboard':
        return '⌨';
    case 'Gamepad':
        return '🎮';
    case 'Phone':
        return '📱';
    default:
        return '🔋';
    }
}

function formatEarbudDetails(details) {
    if (!details)
        return '';
    const parts = [];
    if (details.left !== null && details.left !== undefined)
        parts.push(`G:${details.left}%${details.left_charging ? '⚡' : ''}`);
    if (details.right !== null && details.right !== undefined)
        parts.push(`D:${details.right}%${details.right_charging ? '⚡' : ''}`);
    if (details.case !== null && details.case !== undefined)
        parts.push(`B:${details.case}%${details.case_charging ? '⚡' : ''}`);
    return parts.join('  ');
}

function drawRoundedRect(cr, x, y, w, h, r) {
    const rad = Math.min(r, w / 2, h / 2);
    cr.newSubPath();
    cr.arc(x + w - rad, y + rad, rad, -Math.PI / 2, 0);
    cr.arc(x + w - rad, y + h - rad, rad, 0, Math.PI / 2);
    cr.arc(x + rad, y + h - rad, rad, Math.PI / 2, Math.PI);
    cr.arc(x + rad, y + rad, rad, Math.PI, 1.5 * Math.PI);
    cr.closePath();
}

function drawDeviceVector(cr, kind, cx, cy, r, g, b, a) {
    cr.save();
    cr.setSourceRGBA(r, g, b, a);
    cr.setLineWidth(1.5);
    cr.setLineCap(Cairo.LineCap.ROUND);
    cr.setLineJoin(Cairo.LineJoin.ROUND);

    if (kind === 'Headset') {
        cr.arc(cx, cy + 0.5, 5.0, Math.PI, 2 * Math.PI);
        cr.stroke();
        drawRoundedRect(cr, cx - 6.2, cy - 0.5, 2.6, 5.2, 1.2);
        cr.fill();
        drawRoundedRect(cr, cx + 3.6, cy - 0.5, 2.6, 5.2, 1.2);
        cr.fill();
    } else if (kind === 'Mouse') {
        drawRoundedRect(cr, cx - 3.6, cy - 5.4, 7.2, 10.8, 3.6);
        cr.stroke();
        cr.moveTo(cx, cy - 3.2);
        cr.lineTo(cx, cy - 0.8);
        cr.stroke();
    } else if (kind === 'Keyboard') {
        drawRoundedRect(cr, cx - 6.0, cy - 3.6, 12.0, 7.2, 1.4);
        cr.stroke();
        for (let i = -3; i <= 3; i += 3) {
            cr.moveTo(cx + i - 0.6, cy - 1.2);
            cr.lineTo(cx + i + 0.6, cy - 1.2);
        }
        cr.moveTo(cx - 2.6, cy + 1.4);
        cr.lineTo(cx + 2.6, cy + 1.4);
        cr.stroke();
    } else if (kind === 'Gamepad') {
        drawRoundedRect(cr, cx - 5.8, cy - 3.2, 11.6, 6.4, 2.8);
        cr.stroke();
        cr.moveTo(cx - 3.4, cy);
        cr.lineTo(cx - 1.6, cy);
        cr.moveTo(cx - 2.5, cy - 0.9);
        cr.lineTo(cx - 2.5, cy + 0.9);
        cr.stroke();
        cr.arc(cx + 2.6, cy, 0.9, 0, 2 * Math.PI);
        cr.fill();
    } else if (kind === 'Phone') {
        drawRoundedRect(cr, cx - 3.5, cy - 5.5, 7.0, 11.0, 1.4);
        cr.stroke();
        cr.moveTo(cx - 1.2, cy + 3.4);
        cr.lineTo(cx + 1.2, cy + 3.4);
        cr.stroke();
    } else {
        // Generic battery / Bluetooth node
        drawRoundedRect(cr, cx - 3.4, cy - 4.6, 6.8, 9.6, 1.3);
        cr.stroke();
        drawRoundedRect(cr, cx - 1.4, cy - 6.0, 2.8, 1.4, 0.5);
        cr.fill();
    }
    cr.restore();
}

export default class BluePillExtension extends Extension {
    enable() {
        this._cancellable = new Gio.Cancellable();
        this._pollTimeoutId = 0;
        this._devices = [];
        this._config = {
            visible: true,
            position: 'TopRight',
            custom_x: 100,
            custom_y: 60,
            show_percentage: false,
            show_disconnected: true,
            lock_clickthrough: false,
            opacity: 0.78,
            gnome_top_bar: true,
            gnome_floating_pill: true,
        };

        this._pillHovered = false;
        this._hoveredIdx = -1;
        this._inOverview = Main.overview.visible;
        this._menuDirty = false;
        this._dragging = false;
        this._hasDragged = false;
        this._dragStartPtr = [0, 0];
        this._dragStartPos = [0, 0];
        this._sliderDragging = false;
        this._menuSignals = [];

        this._binPath = this._resolveBinaryPath();

        this._createTopBarIndicator();
        this._createFloatingPill();
        this._createTooltip();

        this._refreshNow();
        this._pollTimeoutId = GLib.timeout_add_seconds(
            GLib.PRIORITY_DEFAULT,
            POLL_SECONDS,
            () => {
                this._refreshNow();
                return GLib.SOURCE_CONTINUE;
            }
        );
    }

    disable() {
        if (this._pollTimeoutId) {
            GLib.source_remove(this._pollTimeoutId);
            this._pollTimeoutId = 0;
        }
        if (this._cancellable) {
            this._cancellable.cancel();
            this._cancellable = null;
        }
        if (this._monitorsChangedId) {
            Main.layoutManager.disconnect(this._monitorsChangedId);
            this._monitorsChangedId = 0;
        }
        if (this._overviewShowingId) {
            Main.overview.disconnect(this._overviewShowingId);
            this._overviewShowingId = 0;
        }
        if (this._overviewHiddenId) {
            Main.overview.disconnect(this._overviewHiddenId);
            this._overviewHiddenId = 0;
        }
        if (this._tooltip) {
            Main.layoutManager.removeChrome(this._tooltip);
            this._tooltip.destroy();
            this._tooltip = null;
        }
        if (this._pill) {
            Main.layoutManager.removeChrome(this._pill);
            this._pill.destroy();
            this._pill = null;
        }
        if (this._indicator) {
            this._indicator.destroy();
            this._indicator = null;
        }
    }

    _resolveBinaryPath() {
        const home = GLib.get_home_dir();
        const cfgFile = GLib.build_filenamev([GLib.get_user_config_dir(), 'bluepill', 'bin_path']);
        try {
            const [ok, bytes] = GLib.file_get_contents(cfgFile);
            if (ok) {
                const path = new TextDecoder().decode(bytes).trim();
                if (path && GLib.file_test(path, GLib.FileTest.IS_EXECUTABLE))
                    return path;
            }
        } catch (_e) {
            // ignore
        }

        const candidates = [
            GLib.build_filenamev([home, '.local', 'bin', 'bluepill']),
            GLib.build_filenamev([home, '.local', 'bin', 'bluepill-linux-x64']),
            '/usr/local/bin/bluepill',
            '/usr/bin/bluepill',
        ];
        for (const c of candidates) {
            if (GLib.file_test(c, GLib.FileTest.IS_EXECUTABLE))
                return c;
        }
        return 'bluepill';
    }

    _visibleDevices() {
        return this._devices.filter((d) => {
            if (d.enabled === false)
                return false;
            if (!this._config.show_disconnected && !d.is_connected)
                return false;
            return true;
        });
    }

    _createTopBarIndicator() {
        this._indicator = new PanelMenu.Button(0.0, 'BluePill', false);
        this._panelBox = new St.BoxLayout({ style_class: 'bluepill-panel-box' });
        this._indicator.add_child(this._panelBox);
        this._indicator.menu.connect('open-state-changed', (_menu, isOpen) => {
            if (isOpen && this._menuDirty) {
                this._menuDirty = false;
                this._rebuildMenu();
            }
        });
        Main.panel.addToStatusArea(this.uuid, this._indicator);
        this._rebuildTopBar();
        this._rebuildMenu();
    }

    _createFloatingPill() {
        this._pill = new St.DrawingArea({
            reactive: true,
            can_focus: false,
            track_hover: true,
        });

        this._pill.connect('repaint', (area) => this._repaintPill(area));

        this._pill.connect('enter-event', () => {
            this._pillHovered = true;
            this._pill.queue_repaint();
            return Clutter.EVENT_PROPAGATE;
        });

        this._pill.connect('leave-event', () => {
            if (!this._dragging) {
                this._pillHovered = false;
                this._hoveredIdx = -1;
                this._syncTooltip();
                this._pill.queue_repaint();
            }
            return Clutter.EVENT_PROPAGATE;
        });

        this._pill.connect('motion-event', (_actor, event) => {
            const [gx, gy] = event.get_coords();
            if (this._dragging) {
                const dx = Math.round(gx - this._dragStartPtr[0]);
                const dy = Math.round(gy - this._dragStartPtr[1]);
                if (!this._hasDragged && Math.abs(dx) + Math.abs(dy) > 4)
                    this._hasDragged = true;
                if (this._hasDragged) {
                    const nx = this._dragStartPos[0] + dx;
                    const ny = this._dragStartPos[1] + dy;
                    this._config.position = 'Custom';
                    this._config.custom_x = nx;
                    this._config.custom_y = ny;
                    this._pill.set_position(nx, ny);
                }
                return Clutter.EVENT_STOP;
            }

            const [px, py] = this._pill.get_transformed_position();
            const lx = gx - px;
            const ly = gy - py;
            const idx = this._hitTestSlot(lx, ly);
            if (idx !== this._hoveredIdx) {
                this._hoveredIdx = idx;
                this._syncTooltip();
            }
            return Clutter.EVENT_PROPAGATE;
        });

        this._pill.connect('button-press-event', (_actor, event) => {
            const btn = event.get_button();
            if (btn === 3) {
                this._hoveredIdx = -1;
                this._syncTooltip();
                this._indicator.menu.toggle();
                return Clutter.EVENT_STOP;
            }
            if (btn === 1) {
                this._dragging = true;
                this._hasDragged = false;
                this._dragStartPtr = event.get_coords();
                this._dragStartPos = [this._pill.x, this._pill.y];
                this._hoveredIdx = -1;
                this._syncTooltip();
                return Clutter.EVENT_STOP;
            }
            return Clutter.EVENT_PROPAGATE;
        });

        this._pill.connect('button-release-event', (_actor, event) => {
            if (event.get_button() === 1 && this._dragging) {
                this._dragging = false;
                if (this._hasDragged) {
                    this._saveConfigPairs([
                        ['position', 'Custom'],
                        ['custom_x', `${Math.round(this._pill.x)}`],
                        ['custom_y', `${Math.round(this._pill.y)}`],
                    ]);
                } else {
                    this._indicator.menu.toggle();
                }
                this._pill.queue_repaint();
                return Clutter.EVENT_STOP;
            }
            return Clutter.EVENT_PROPAGATE;
        });

        Main.layoutManager.addChrome(this._pill, {
            affectsStruts: false,
            trackFullscreen: false,
        });

        this._monitorsChangedId = Main.layoutManager.connect('monitors-changed', () => {
            this._layoutFloatingPill();
        });
        this._overviewShowingId = Main.overview.connect('showing', () => {
            this._inOverview = true;
            this._updatePillVisibility();
        });
        this._overviewHiddenId = Main.overview.connect('hidden', () => {
            this._inOverview = false;
            this._updatePillVisibility();
        });

        this._layoutFloatingPill();
    }

    _createTooltip() {
        this._tooltip = new St.BoxLayout({
            style_class: 'bluepill-tooltip',
            reactive: false,
            visible: false,
        });
        if ('orientation' in this._tooltip)
            this._tooltip.orientation = Clutter.Orientation.VERTICAL;
        else
            this._tooltip.vertical = true;
        this._tipTitle = new St.Label({ style_class: 'bluepill-tooltip-title' });
        this._tipSub = new St.Label({ style_class: 'bluepill-tooltip-sub' });
        this._tooltip.add_child(this._tipTitle);
        this._tooltip.add_child(this._tipSub);

        Main.layoutManager.addChrome(this._tooltip, {
            affectsStruts: false,
            trackFullscreen: false,
        });
    }

    _pillDimensions() {
        const vis = this._visibleDevices();
        const count = Math.max(vis.length, 1);
        const showPct = this._config.show_percentage;
        const pillW = showPct ? 42 : 36;
        const slotH = showPct ? 44 : 30;
        const padY = showPct ? 5 : 3;
        const pillH = padY * 2 + count * slotH;
        return {
            vis,
            count,
            showPct,
            pillW,
            slotH,
            padY,
            pillH,
            winW: pillW + 8,
            winH: pillH + 18,
        };
    }

    _hitTestSlot(lx, ly) {
        const { vis, pillW, slotH, padY, pillH } = this._pillDimensions();
        if (vis.length === 0)
            return -1;
        const ox = 4;
        const oy = 4;
        if (lx < ox || lx > ox + pillW || ly < oy + padY || ly > oy + pillH - padY)
            return -1;
        const idx = Math.floor((ly - oy - padY) / slotH);
        return idx >= 0 && idx < vis.length ? idx : -1;
    }

    _layoutFloatingPill() {
        if (!this._pill)
            return;
        const { winW, winH } = this._pillDimensions();
        this._pill.set_size(winW, winH);

        const mon = Main.layoutManager.primaryMonitor || Main.layoutManager.monitors[0];
        if (!mon)
            return;

        const margin = 14;
        const topPad = Main.panel ? Main.panel.height + 10 : margin;
        let x, y;
        switch (this._config.position) {
        case 'TopLeft':
            x = mon.x + margin;
            y = mon.y + topPad;
            break;
        case 'BottomRight':
            x = mon.x + mon.width - winW - margin;
            y = mon.y + mon.height - winH - margin;
            break;
        case 'BottomLeft':
            x = mon.x + margin;
            y = mon.y + mon.height - winH - margin;
            break;
        case 'Custom':
            x = Math.max(mon.x, Math.min(this._config.custom_x, mon.x + mon.width - winW));
            y = Math.max(mon.y, Math.min(this._config.custom_y, mon.y + mon.height - winH));
            break;
        case 'TopRight':
        default:
            x = mon.x + mon.width - winW - margin;
            y = mon.y + topPad;
            break;
        }
        this._pill.set_position(x, y);
        this._updatePillVisibility();
        this._pill.queue_repaint();
    }

    _updatePillVisibility() {
        if (!this._pill)
            return;
        const show = this._config.visible
            && this._config.gnome_floating_pill
            && !this._inOverview;
        this._pill.visible = show;
        if (!show && this._tooltip)
            this._tooltip.visible = false;
    }

    _syncTooltip() {
        if (!this._tooltip || !this._pill)
            return;
        const vis = this._visibleDevices();
        if (this._hoveredIdx < 0 || this._hoveredIdx >= vis.length || !this._pill.visible) {
            this._tooltip.visible = false;
            return;
        }

        const dev = vis[this._hoveredIdx];
        const chg = dev.is_charging ? ' ⚡' : '';
        const status = dev.is_connected ? `${dev.battery_percent}%${chg}` : `${dev.battery_percent}% (hors ligne)`;
        this._tipTitle.set_text(`${dev.name}  •  ${status}`);

        const det = formatEarbudDetails(dev.details);
        if (det) {
            this._tipSub.set_text(det);
            this._tipSub.visible = true;
        } else {
            this._tipSub.visible = false;
        }

        const { slotH, padY } = this._pillDimensions();
        const mon = Main.layoutManager.primaryMonitor || Main.layoutManager.monitors[0];
        const [, tipNatW] = this._tooltip.get_preferred_width(-1);
        const [, tipNatH] = this._tooltip.get_preferred_height(tipNatW);

        const placeLeft = mon
            ? (this._pill.x + this._pill.width / 2) > (mon.x + mon.width / 2)
            : true;
        const tx = placeLeft
            ? Math.round(this._pill.x - tipNatW - 8)
            : Math.round(this._pill.x + this._pill.width + 8);
        const slotCy = 4 + padY + this._hoveredIdx * slotH + slotH / 2;
        let ty = Math.round(this._pill.y + slotCy - tipNatH / 2);
        if (mon)
            ty = Math.max(mon.y + 4, Math.min(ty, mon.y + mon.height - tipNatH - 4));

        this._tooltip.set_position(tx, ty);
        this._tooltip.visible = true;
    }

    _repaintPill(area) {
        const cr = area.get_context();
        const [width, height] = area.get_surface_size();
        const opacity = Math.max(0, Math.min(1, this._config.opacity));

        cr.setOperator(Cairo.Operator.CLEAR);
        cr.paint();
        cr.setOperator(Cairo.Operator.OVER);

        if (opacity <= 0.01) {
            cr.$dispose();
            return;
        }

        const { vis, showPct, pillW, slotH, padY, pillH } = this._pillDimensions();
        const ox = 4;
        const oy = 4;
        const cx = ox + pillW / 2;
        const radius = Math.min(pillW / 2, pillH / 2);

        // Drop shadow
        drawRoundedRect(cr, ox, oy + 1, pillW, pillH, radius);
        cr.setSourceRGBA(0, 0, 0, (this._pillHovered ? 0.35 : 0.12) * opacity);
        cr.fill();

        // Dark-glass background
        drawRoundedRect(cr, ox, oy, pillW, pillH, radius);
        cr.setSourceRGBA(15 / 255, 18 / 255, 26 / 255, (this._pillHovered ? 0.78 : 0.30) * opacity);
        cr.fill();

        if (this._pillHovered) {
            drawRoundedRect(cr, ox + 0.5, oy + 0.5, pillW - 1, pillH - 1, radius);
            cr.setSourceRGBA(1, 1, 1, 0.14 * opacity);
            cr.setLineWidth(1);
            cr.stroke();
        }

        if (vis.length === 0) {
            const cy = oy + pillH / 2;
            cr.setSourceRGBA(1, 1, 1, 0.14 * opacity);
            cr.setLineWidth(2.0);
            cr.arc(cx, cy, 12.2, 0, 2 * Math.PI);
            cr.stroke();
            drawDeviceVector(cr, 'Generic', cx, cy, 0.58, 0.64, 0.72, 0.78 * opacity);
        } else {
            for (let i = 0; i < vis.length; i++) {
                const dev = vis[i];
                const slotTop = oy + padY + i * slotH;
                if (i > 0) {
                    cr.setSourceRGBA(1, 1, 1, (this._pillHovered ? 0.12 : 0.06) * opacity);
                    cr.setLineWidth(1);
                    cr.moveTo(ox + 8, slotTop);
                    cr.lineTo(ox + pillW - 8, slotTop);
                    cr.stroke();
                }

                const [br, bg, bb] = batteryRgb(dev.battery_percent, dev.is_connected);
                const ringCy = showPct ? slotTop + 16 : slotTop + slotH / 2;
                const ringR = 12.2;

                // Track ring
                cr.setSourceRGBA(1, 1, 1, 0.14 * opacity);
                cr.setLineWidth(2.1);
                cr.arc(cx, ringCy, ringR, 0, 2 * Math.PI);
                cr.stroke();

                // Active battery arc starting at top (-PI/2)
                const frac = Math.max(0, Math.min(1, dev.battery_percent / 100));
                if (frac > 0) {
                    cr.setSourceRGBA(br, bg, bb, 0.96 * opacity);
                    cr.setLineWidth(2.2);
                    cr.setLineCap(Cairo.LineCap.ROUND);
                    cr.arc(cx, ringCy, ringR, -Math.PI / 2, -Math.PI / 2 + frac * 2 * Math.PI);
                    cr.stroke();
                }

                // Device vector icon
                drawDeviceVector(cr, dev.kind, cx, ringCy, 0.94, 0.96, 0.98, 0.95 * opacity);

                // Charging bolt dot
                if (dev.is_charging) {
                    cr.setSourceRGBA(0.22, 0.74, 0.97, 0.95 * opacity);
                    cr.arc(cx + 9.5, ringCy - 9.5, 3.0, 0, 2 * Math.PI);
                    cr.fill();
                }

                // Optional percentage text
                if (showPct) {
                    cr.selectFontFace('Sans', Cairo.FontSlant.NORMAL, Cairo.FontWeight.BOLD);
                    cr.setFontSize(9.5);
                    const txt = `${dev.battery_percent}%`;
                    const ext = cr.textExtents(txt);
                    cr.setSourceRGBA(br, bg, bb, 0.95 * opacity);
                    cr.moveTo(cx - ext.width / 2, slotTop + 38.5);
                    cr.showText(txt);
                }
            }
        }

        // Subtle hover grip pill at bottom
        if (this._pillHovered && height > oy + pillH + 10) {
            const capW = 24;
            const capH = 10;
            const capX = cx - capW / 2;
            const capY = oy + pillH + 3;
            drawRoundedRect(cr, capX, capY, capW, capH, 5);
            cr.setSourceRGBA(15 / 255, 18 / 255, 26 / 255, 0.85 * opacity);
            cr.fill();
            cr.setSourceRGBA(1, 1, 1, 0.65 * opacity);
            for (const dx of [-5, 0, 5]) {
                cr.arc(cx + dx, capY + capH / 2, 1.2, 0, 2 * Math.PI);
                cr.fill();
            }
        }

        cr.$dispose();
    }

    _rebuildTopBar() {
        this._panelBox.destroy_all_children();
        this._indicator.visible = this._config.gnome_top_bar || !this._config.gnome_floating_pill;

        const vis = this._visibleDevices();
        if (vis.length === 0) {
            const chip = new St.BoxLayout({ style_class: 'bluepill-panel-chip' });
            chip.add_child(new St.Label({
                text: '🔋 --',
                style_class: 'bluepill-panel-pct bluepill-pct-off',
                y_align: Clutter.ActorAlign.CENTER,
            }));
            this._panelBox.add_child(chip);
            return;
        }

        for (const dev of vis) {
            const chip = new St.BoxLayout({ style_class: 'bluepill-panel-chip' });
            chip.add_child(new St.Label({
                text: kindGlyph(dev.kind),
                style_class: 'bluepill-panel-icon',
                y_align: Clutter.ActorAlign.CENTER,
            }));
            const bolt = dev.is_charging ? '⚡' : '';
            const cls = dev.is_charging ? 'bluepill-pct-chg' : batteryClass(dev.battery_percent, dev.is_connected);
            chip.add_child(new St.Label({
                text: `${dev.battery_percent}%${bolt}`,
                style_class: `bluepill-panel-pct ${cls}`,
                y_align: Clutter.ActorAlign.CENTER,
            }));
            this._panelBox.add_child(chip);
        }
    }

    _rebuildMenu() {
        const menu = this._indicator.menu;
        menu.removeAll();

        if (this._devices.length === 0) {
            const emptyItem = new PopupMenu.PopupMenuItem('Aucun périphérique sans fil détecté', {
                reactive: false,
            });
            menu.addMenuItem(emptyItem);
        } else {
            for (const dev of this._devices) {
                const enabled = dev.enabled !== false;
                const bolt = dev.is_charging ? ' ⚡' : '';
                const stateTxt = dev.is_connected ? `${dev.battery_percent}%${bolt}` : `${dev.battery_percent}% (hors ligne)`;
                const label = `${kindGlyph(dev.kind)}  ${dev.name} — ${stateTxt}`;
                const item = new PopupMenu.PopupSwitchMenuItem(label, enabled);
                item.connect('toggled', (_item, state) => {
                    dev.enabled = state;
                    this._runBinary(['--toggle-device', dev.id, state ? 'on' : 'off'], () => {});
                    this._rebuildTopBar();
                    this._layoutFloatingPill();
                });
                menu.addMenuItem(item);

                const det = formatEarbudDetails(dev.details);
                if (det) {
                    const subItem = new PopupMenu.PopupMenuItem(`      ${det}`, { reactive: false });
                    subItem.label.add_style_class_name('bluepill-menu-dev-sub');
                    menu.addMenuItem(subItem);
                }
            }
        }

        menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());

        const topBarSwitch = new PopupMenu.PopupSwitchMenuItem(
            'Indicateur barre du haut',
            this._config.gnome_top_bar
        );
        topBarSwitch.connect('toggled', (_item, state) => {
            this._config.gnome_top_bar = state;
            this._saveConfigPairs([['gnome_top_bar', state ? 'true' : 'false']]);
            this._rebuildTopBar();
        });
        menu.addMenuItem(topBarSwitch);

        const pillSwitch = new PopupMenu.PopupSwitchMenuItem(
            'Pilule flottante (Overlay)',
            this._config.gnome_floating_pill
        );
        pillSwitch.connect('toggled', (_item, state) => {
            this._config.gnome_floating_pill = state;
            this._saveConfigPairs([['gnome_floating_pill', state ? 'true' : 'false']]);
            this._rebuildTopBar();
            this._updatePillVisibility();
        });
        menu.addMenuItem(pillSwitch);

        const pctSwitch = new PopupMenu.PopupSwitchMenuItem(
            'Afficher % sur la pilule',
            this._config.show_percentage
        );
        pctSwitch.connect('toggled', (_item, state) => {
            this._config.show_percentage = state;
            this._saveConfigPairs([['show_percentage', state ? 'true' : 'false']]);
            this._layoutFloatingPill();
        });
        menu.addMenuItem(pctSwitch);

        const offSwitch = new PopupMenu.PopupSwitchMenuItem(
            'Appareils hors-ligne',
            this._config.show_disconnected
        );
        offSwitch.connect('toggled', (_item, state) => {
            this._config.show_disconnected = state;
            this._saveConfigPairs([['show_disconnected', state ? 'true' : 'false']]);
            this._rebuildTopBar();
            this._layoutFloatingPill();
        });
        menu.addMenuItem(offSwitch);

        const posItem = new PopupMenu.PopupMenuItem(`Position : ${this._config.position}`);
        posItem.connect('activate', () => {
            const order = ['TopRight', 'TopLeft', 'BottomLeft', 'BottomRight'];
            const idx = order.indexOf(this._config.position);
            const next = order[(idx + 1) % order.length];
            this._config.position = next;
            posItem.label.set_text(`Position : ${next}`);
            this._saveConfigPairs([['position', next]]);
            this._layoutFloatingPill();
        });
        menu.addMenuItem(posItem);

        // Opacity slider
        const sliderItem = new PopupMenu.PopupBaseMenuItem({ activate: false });
        const sliderLabel = new St.Label({
            text: `Opacité ${Math.round(this._config.opacity * 100)}%`,
            style_class: 'bluepill-slider-label',
            y_align: Clutter.ActorAlign.CENTER,
        });
        const slider = new Slider(this._config.opacity);
        slider.connect('drag-begin', () => {
            this._sliderDragging = true;
        });
        slider.connect('drag-end', () => {
            this._sliderDragging = false;
            const op = Math.max(0, Math.min(1, slider.value));
            this._config.opacity = op;
            this._saveConfigPairs([['opacity', op.toFixed(2)]]);
        });
        slider.connect('notify::value', () => {
            const op = Math.max(0, Math.min(1, slider.value));
            this._config.opacity = op;
            sliderLabel.set_text(`Opacité ${Math.round(op * 100)}%`);
            if (this._pill)
                this._pill.queue_repaint();
            if (!this._sliderDragging)
                this._saveConfigPairs([['opacity', op.toFixed(2)]]);
        });
        sliderItem.add_child(sliderLabel);
        sliderItem.add_child(slider);
        menu.addMenuItem(sliderItem);

        menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());

        const refreshItem = new PopupMenu.PopupMenuItem('Actualiser maintenant');
        refreshItem.connect('activate', () => this._refreshNow());
        menu.addMenuItem(refreshItem);

        const updateItem = new PopupMenu.PopupMenuItem('Mettre à jour BluePill');
        updateItem.connect('activate', () => {
            this._runBinary(['--update', '--notify'], () => this._refreshNow());
        });
        menu.addMenuItem(updateItem);
    }

    _saveConfigPairs(pairs) {
        const args = ['--set', ...pairs.map(([k, v]) => `${k}=${v}`)];
        this._runBinary(args, () => {});
    }

    _runBinary(args, callback) {
        try {
            const proc = Gio.Subprocess.new(
                [this._binPath, ...args],
                Gio.SubprocessFlags.STDOUT_PIPE | Gio.SubprocessFlags.STDERR_SILENCE
            );
            proc.communicate_utf8_async(null, this._cancellable, (p, res) => {
                try {
                    const [, stdout] = p.communicate_utf8_finish(res);
                    if (p.get_successful() && callback)
                        callback(stdout || '');
                } catch (_e) {
                    // cancelled or failed
                }
            });
        } catch (_e) {
            // binary missing
        }
    }

    _refreshNow() {
        this._runBinary(['--json'], (stdout) => {
            try {
                const parsed = JSON.parse(stdout);
                if (parsed && parsed.config) {
                    this._config = {
                        ...this._config,
                        ...parsed.config,
                    };
                }
                if (parsed && Array.isArray(parsed.devices))
                    this._devices = parsed.devices;
                this._rebuildTopBar();
                if (this._indicator && (this._indicator.menu.isOpen || this._sliderDragging))
                    this._menuDirty = true;
                else
                    this._rebuildMenu();
                this._layoutFloatingPill();
                this._syncTooltip();
            } catch (_e) {
                // ignore malformed json
            }
        });
    }
}
