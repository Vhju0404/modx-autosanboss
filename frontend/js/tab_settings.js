(function () {
  'use strict';
  var SB = (window.SB = window.SB || {});
  var draftSkills = {};

  SB.initSettings = function () {
    var cfg = SB.state.settings || {};
    document.getElementById('set-wait-map').innerHTML = SB.buildMapOptions(true, cfg.wait_map_id);
    document.getElementById('camp-add-map').innerHTML = SB.buildMapOptions(false, 79);
    fillSettingsForm(cfg);
    renderPresets();
    renderCustomBosses();

    document.getElementById('btn-save-settings').addEventListener('click', saveSettingsFromForm);
    var saveCampBtn = document.getElementById('btn-save-camp');
    if (saveCampBtn) saveCampBtn.addEventListener('click', saveSettingsFromForm);
    document.getElementById('btn-add-custom-boss').addEventListener('click', addCustomBoss);
    document.getElementById('btn-skills-auto').addEventListener('click', function () {
      draftSkills = {};
      renderSkillCombo();
    });
    document.getElementById('btn-skills-boss').addEventListener('click', function () {
      var preset = [0, 1, 9, 2, 17, 3, 4, 5, 13, 19, 21];
      draftSkills = {};
      for (var i = 0; i < preset.length; i++) draftSkills[preset[i]] = true;
      renderSkillCombo();
    });
    initCampControls();
  };

  function parseCampMapIds(raw) {
    var parts = String(raw || '').split(',');
    var seen = {};
    var out = [];
    for (var i = 0; i < parts.length; i++) {
      var n = parseInt(parts[i].trim(), 10);
      if (!isNaN(n) && n >= 0 && n <= 250 && !seen[n]) {
        seen[n] = true;
        out.push(n);
        if (out.length >= 16) break;
      }
    }
    return out;
  }

  function renderCampPreview() {
    var inp = document.getElementById('set-camp-maps');
    var box = document.getElementById('camp-maps-preview');
    if (!inp || !box) return;
    var ids = parseCampMapIds(inp.value);
    if (!ids.length) {
      box.innerHTML = '<span class="muted">Chưa chọn map Camp sẵn (chọn nhanh ở trên hoặc thêm từng map).</span>';
      return;
    }
    var html = '';
    for (var i = 0; i < ids.length; i++) {
      html += '<button type="button" class="camp-tag" data-rm-camp="' + ids[i] + '" title="Bấm để bỏ M' + ids[i] + '">M' + ids[i] + ' · ' + SB.esc(SB.mapName(ids[i])) + ' ✕</button>';
    }
    box.innerHTML = html;
    var tags = box.querySelectorAll('[data-rm-camp]');
    for (var j = 0; j < tags.length; j++) {
      tags[j].addEventListener('click', function () {
        var rm = parseInt(this.getAttribute('data-rm-camp'), 10);
        var cur = parseCampMapIds(inp.value).filter(function (x) { return x !== rm; });
        inp.value = cur.join(', ');
        renderCampPreview();
      });
    }
  }

  function initCampControls() {
    var inp = document.getElementById('set-camp-maps');
    if (inp) inp.addEventListener('input', renderCampPreview);

    var addBtn = document.getElementById('btn-camp-add');
    if (addBtn) {
      addBtn.addEventListener('click', function () {
        var sel = document.getElementById('camp-add-map');
        var mid = parseInt(sel.value, 10);
        if (isNaN(mid)) return;
        var cur = parseCampMapIds(inp.value);
        if (cur.indexOf(mid) === -1 && cur.length < 16) cur.push(mid);
        inp.value = cur.join(', ');
        document.getElementById('set-camp-enabled').checked = true;
        renderCampPreview();
      });
    }

    var pBtns = document.querySelectorAll('[data-camp-preset]');
    for (var i = 0; i < pBtns.length; i++) {
      pBtns[i].addEventListener('click', function () {
        var raw = this.getAttribute('data-camp-preset') || '';
        var ids = parseCampMapIds(raw);
        inp.value = ids.join(', ');
        document.getElementById('set-camp-enabled').checked = ids.length > 0;
        renderCampPreview();
      });
    }
  }

  function setDraftSkillsFromList(arr) {
    draftSkills = {};
    var list = arr || [];
    for (var i = 0; i < list.length; i++) {
      var n = parseInt(list[i], 10);
      if (!isNaN(n) && n >= 0 && n <= 127) draftSkills[n] = true;
    }
    renderSkillCombo();
  }

  function getSelectedSkillIds() {
    var out = [];
    for (var k in draftSkills) {
      if (Object.prototype.hasOwnProperty.call(draftSkills, k) && draftSkills[k]) {
        out.push(parseInt(k, 10));
      }
    }
    out.sort(function (a, b) { return a - b; });
    return out;
  }

  function renderSkillCombo() {
    var box = document.getElementById('skill-combo-groups');
    if (!box) return;
    var groups = SB.PLANET_SKILLS || [];
    var html = '';
    for (var g = 0; g < groups.length; g++) {
      var grp = groups[g];
      html += '<div class="skill-planet-group">'
        + '<div class="skill-planet-title">' + SB.esc(grp.planet) + '</div>'
        + '<div class="skill-chip-grid">';
      for (var i = 0; i < grp.items.length; i++) {
        var sk = grp.items[i];
        var cls = 'skill-chip' + (sk.kind === 'sup' ? ' support' : '') + (draftSkills[sk.id] ? ' active' : '');
        html += '<button type="button" class="' + cls + '" data-skill-id="' + sk.id + '">[' + sk.id + '] ' + SB.esc(sk.name) + '</button>';
      }
      html += '</div></div>';
    }
    box.innerHTML = html;

    var ids = getSelectedSkillIds();
    var cntEl = document.getElementById('skill-selected-count');
    if (cntEl) cntEl.textContent = ids.length ? (ids.length + ' skill ([' + ids.join(', ') + '])') : 'Tự động (skill mạnh nhất)';

    var btns = box.querySelectorAll('[data-skill-id]');
    for (var b = 0; b < btns.length; b++) {
      btns[b].addEventListener('click', function () {
        var id = parseInt(this.getAttribute('data-skill-id'), 10);
        if (draftSkills[id]) delete draftSkills[id];
        else draftSkills[id] = true;
        renderSkillCombo();
      });
    }
  }

  function fillSettingsForm(cfg) {
    document.getElementById('set-vip-names').value = (cfg.vip_names || []).join('\n');
    document.getElementById('set-vip-reserve').value = cfg.vip_reserve_slots;
    document.getElementById('set-phase-grace').value = cfg.phase_grace_sec;
    document.getElementById('set-hunt-ttl').value = cfg.hunt_ttl_sec;
    document.getElementById('set-max-passes').value = cfg.max_sweep_passes;
    document.getElementById('set-stop-hp').value = cfg.stop_hp_pct;
    document.getElementById('set-wait-map').value = String(cfg.wait_map_id);
    document.getElementById('set-bean-hp').value = cfg.eat_bean_hp_pct;
    document.getElementById('set-bean-mp').value = cfg.eat_bean_mp_pct;
    document.getElementById('set-launch-delay').value = cfg.launch_delay_ms;
    document.getElementById('set-eco-mode').value = cfg.eco_mode || 'grid';
    setDraftSkillsFromList(cfg.attack_skill_ids);
    document.getElementById('set-safe-corner').checked = !!cfg.keep_safe_corner;
    document.getElementById('set-use-shield').checked = !!cfg.use_shield;
    document.getElementById('set-use-buffs').checked = !!cfg.use_buffs;
    document.getElementById('set-eat-bean').checked = !!cfg.eat_bean;
    document.getElementById('set-auto-loot').checked = !!cfg.auto_loot_boss;
    document.getElementById('set-use-capsule').checked = !!cfg.use_capsule;
    document.getElementById('set-auto-lock').checked = !!cfg.auto_lock_on_find;
    document.getElementById('set-only-notify').checked = !!cfg.only_notify_bosses;
    document.getElementById('set-active-watch').checked = !!cfg.active_watch_enabled;
    document.getElementById('set-watch-interval').value = cfg.active_watch_interval_sec || 90;
    document.getElementById('set-camp-enabled').checked = !!cfg.camp_enabled;
    document.getElementById('set-camp-maps').value = (cfg.camp_map_ids || []).join(', ');
    renderCampPreview();
  }

  function renderPresets() {
    var box = document.getElementById('preset-list');
    var enabled = (SB.state.settings && SB.state.settings.enabled_presets) || [];
    var presets = SB.state.presets || [];
    var html = '';
    for (var i = 0; i < presets.length; i++) {
      var p = presets[i];
      var chk = enabled.indexOf(p.id) !== -1 ? ' checked' : '';
      var badge = p.has_notify
        ? '<span class="chip chip-info">cmd=93</span>'
        : '<span class="chip chip-warn">Quét map</span>';
      html += '<label class="preset-item">'
        + '<div class="preset-item-left">'
        + '<input type="checkbox" class="preset-chk" value="' + SB.esc(p.id) + '"' + chk + ' />'
        + '<div><div class="preset-title">' + SB.esc(p.label) + '</div>'
        + '<div class="preset-sub">' + SB.esc(p.planet_hint) + (p.min_task_id > 0 ? (' · Yêu cầu NV#' + p.min_task_id) : '') + '</div></div>'
        + '</div>'
        + badge
        + '</label>';
    }
    box.innerHTML = html;
  }

  function renderCustomBosses() {
    var box = document.getElementById('custom-boss-list');
    var list = (SB.state.settings && SB.state.settings.custom_bosses) || [];
    if (!list.length) {
      box.innerHTML = '<div class="muted">Chưa có Boss sự kiện / tùy chỉnh.</div>';
      return;
    }
    var html = '';
    for (var i = 0; i < list.length; i++) {
      var c = list[i];
      var mapsTxt = (c.map_ids && c.map_ids.length) ? ('Map: ' + c.map_ids.join(', ')) : 'Mọi map';
      html += '<div class="custom-boss-row">'
        + '<div><b>' + SB.esc(c.name) + '</b> <span class="muted">[' + SB.esc((c.name_patterns || []).join(', ')) + '] · ' + SB.esc(mapsTxt)
        + ' · ' + (c.require_notify ? 'Theo cmd=93' : ('Quét mỗi ' + c.scan_interval_sec + 's')) + '</span></div>'
        + '<button class="btn btn-xs btn-danger" data-del-cb="' + SB.esc(c.id) + '">Xóa</button>'
        + '</div>';
    }
    box.innerHTML = html;
    var btns = box.querySelectorAll('[data-del-cb]');
    for (var j = 0; j < btns.length; j++) {
      btns[j].addEventListener('click', function () {
        SB.rpc('DeleteCustomBoss', [this.getAttribute('data-del-cb')])
          .then(function (s) {
            SB.state.settings = s;
            renderCustomBosses();
            SB.toast('Đã xóa Boss tùy chỉnh');
          });
      });
    }
  }

  function saveSettingsFromForm() {
    var cfg = Object.assign({}, SB.state.settings);
    cfg.vip_names = document.getElementById('set-vip-names').value
      .split(/\r?\n/)
      .map(function (s) { return s.trim(); })
      .filter(function (s) { return s.length > 0; });
    cfg.vip_reserve_slots = parseInt(document.getElementById('set-vip-reserve').value, 10) || 0;
    cfg.phase_grace_sec = parseInt(document.getElementById('set-phase-grace').value, 10) || 0;
    cfg.hunt_ttl_sec = parseInt(document.getElementById('set-hunt-ttl').value, 10) || 60;
    cfg.max_sweep_passes = parseInt(document.getElementById('set-max-passes').value, 10) || 1;
    cfg.stop_hp_pct = parseInt(document.getElementById('set-stop-hp').value, 10) || 0;
    cfg.wait_map_id = parseInt(document.getElementById('set-wait-map').value, 10);
    if (isNaN(cfg.wait_map_id)) cfg.wait_map_id = -1;
    cfg.eat_bean_hp_pct = parseInt(document.getElementById('set-bean-hp').value, 10) || 45;
    cfg.eat_bean_mp_pct = parseInt(document.getElementById('set-bean-mp').value, 10) || 20;
    cfg.launch_delay_ms = parseInt(document.getElementById('set-launch-delay').value, 10) || 1500;
    cfg.eco_mode = document.getElementById('set-eco-mode').value;
    cfg.attack_skill_ids = getSelectedSkillIds();
    cfg.keep_safe_corner = document.getElementById('set-safe-corner').checked;
    cfg.use_shield = document.getElementById('set-use-shield').checked;
    cfg.use_buffs = document.getElementById('set-use-buffs').checked;
    cfg.eat_bean = document.getElementById('set-eat-bean').checked;
    cfg.auto_loot_boss = document.getElementById('set-auto-loot').checked;
    cfg.use_capsule = document.getElementById('set-use-capsule').checked;
    cfg.auto_lock_on_find = document.getElementById('set-auto-lock').checked;
    cfg.only_notify_bosses = document.getElementById('set-only-notify').checked;
    cfg.active_watch_enabled = document.getElementById('set-active-watch').checked;
    cfg.active_watch_interval_sec = parseInt(document.getElementById('set-watch-interval').value, 10) || 90;
    cfg.camp_enabled = document.getElementById('set-camp-enabled').checked;
    cfg.camp_map_ids = parseCampMapIds(document.getElementById('set-camp-maps').value);

    var chks = document.querySelectorAll('#preset-list .preset-chk');
    var nextPresets = [];
    for (var i = 0; i < chks.length; i++) {
      if (chks[i].checked) nextPresets.push(chks[i].value);
    }
    cfg.enabled_presets = nextPresets;

    SB.rpc('SaveSettings', [cfg])
      .then(function (saved) {
        SB.state.settings = saved;
        fillSettingsForm(saved);
        SB.renderHeaderAndStatus();
        SB.toast('💾 Đã lưu cài đặt & đồng bộ dàn acc');
      })
      .catch(function (e) { SB.toast('Lỗi: ' + e.message); });
  }

  function addCustomBoss() {
    var name = document.getElementById('cb-name').value.trim();
    var pats = document.getElementById('cb-patterns').value
      .split(',')
      .map(function (s) { return s.trim(); })
      .filter(function (s) { return s.length > 0; });
    var maps = document.getElementById('cb-maps').value
      .split(',')
      .map(function (s) { return parseInt(s.trim(), 10); })
      .filter(function (n) { return !isNaN(n) && n >= 0; });
    var reqNotify = document.getElementById('cb-notify').checked;
    var interval = parseInt(document.getElementById('cb-interval').value, 10) || 90;
    var multi = document.getElementById('cb-multiphase').checked;
    if (!name || !pats.length) {
      SB.toast('Nhập Tên và ít nhất 1 từ khóa tên Boss');
      return;
    }
    SB.rpc('AddCustomBoss', [name, pats, maps, reqNotify, interval, multi])
      .then(function (s) {
        SB.state.settings = s;
        document.getElementById('cb-name').value = '';
        document.getElementById('cb-patterns').value = '';
        document.getElementById('cb-maps').value = '';
        renderCustomBosses();
        SB.toast('➕ Đã thêm Boss tùy chỉnh: ' + name);
      })
      .catch(function (e) { SB.toast('Lỗi: ' + e.message); });
  }
})();
