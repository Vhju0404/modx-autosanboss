(function () {
  'use strict';
  var SB = (window.SB = window.SB || {});

  var NRO_MAP_NAMES = [
    'Làng Aru', 'Đồi hoa cúc', 'Thung lũng tre', 'Rừng nấm', 'Rừng xương',
    'Đảo Kamê', 'Đông Karin', 'Làng Mori', 'Đồi nấm tím', 'Thị trấn Moori',
    'Thung lũng Namếc', 'Thung lũng Maima', 'Vực maima', 'Đảo Guru', 'Làng Kakarot',
    'Đồi hoang', 'Làng Plant', 'Rừng nguyên sinh', 'Rừng thông Xayda', 'Thành phố Vegeta',
    'Vách núi đen', 'Nhà Gôhan', 'Nhà Moori', 'Nhà Broly', 'Trạm tàu vũ trụ (TĐ)',
    'Trạm tàu vũ trụ (NM)', 'Trạm tàu vũ trụ (XD)', 'Rừng Bamboo', 'Rừng dương xỉ', 'Nam Kamê',
    'Đảo Bulông', 'Núi hoa vàng', 'Núi hoa tím', 'Nam Guru', 'Đông Nam Guru',
    'Rừng cọ', 'Rừng đá', 'Thung lũng đen', 'Bờ vực đen', 'Vách núi Aru',
    'Vách núi Moori', 'Vực Plant', 'Vách núi Aru (Đ)', 'Vách núi Moori (Đ)', 'Vách núi Kakarot',
    'Thần điện', 'Tháp Karin', 'Rừng Karin', 'Hành tinh Kaio', 'Phòng tập thời gian',
    'Thánh địa Kaio', 'Đấu trường', 'Đại hội võ thuật', 'Tường thành 1', 'Tầng 3',
    'Tầng 1', 'Tầng 2', 'Tầng 4', 'Tường thành 2', 'Tường thành 3',
    'Trại độc nhãn 1', 'Trại độc nhãn 2', 'Trại độc nhãn 3', 'Trại lính Fide', 'Núi dây leo',
    'Núi cây quỷ', 'Trại quỷ già', 'Vực chết', 'Thung lũng Nappa', 'Vực cấm',
    'Núi Appule', 'Căn cứ Raspberry', 'Thung lũng Raspberry', 'Thung lũng chết', 'Đồi cây Fide',
    'Khe núi tử thần', 'Núi đá', 'Rừng đá (Fide)', 'Lãnh địa Fize', 'Núi khỉ đỏ',
    'Núi khỉ vàng', 'Hang quỷ chim', 'Núi khỉ đen', 'Hang khỉ đen', 'Siêu Thị',
    'Hành tinh M-2', 'Hành tinh Polaris', 'Hành tinh Cretaceous', 'Hành tinh Monmaasu', 'Hành tinh Rudeeze',
    'Hành tinh Gelbo', 'Hành tinh Tigere', 'Thành phố phía đông', 'Thành phố phía nam', 'Đảo Balê',
    'Map 95', 'Cao nguyên', 'Thành phố phía bắc', 'Ngọn núi phía bắc', 'Thung lũng phía bắc',
    'Thị trấn Ginder', 'Map 101', 'Nhà Bunma', 'Võ đài Xên bọ hung', 'Sân sau siêu thị',
    'Cánh đồng tuyết', 'Rừng tuyết', 'Núi tuyết', 'Dòng sông băng', 'Rừng băng',
    'Hang băng', 'Đông Nam Karin', 'Võ đài Hạt Mít', 'Đại hội võ thuật', 'Cổng phi thuyền',
    'Phòng chờ', 'Thánh địa Kaio', 'Cửa Ải 1', 'Cửa Ải 2', 'Cửa Ải 3',
    'Phòng chỉ huy', 'Đấu trường', 'Ngũ Hành Sơn 1', 'Ngũ Hành Sơn 2', 'Ngũ Hành Sơn 3',
    'Võ đài Bang', 'Thành phố Santa', 'Cổng phi thuyền', 'Bụng Mabư', 'Đại hội võ thuật',
    'Đại hội võ thuật Vũ Trụ', 'Hành Tinh Yardart', 'Hành Tinh Yardart 2', 'Hành Tinh Yardart 3', 'ĐHVT Vũ Trụ 6-7'
  ];

  var HOT_BOSS_MAPS = [
    82, 83, 79, 80,
    92, 93, 94, 96, 97, 98, 99, 100, 102, 103, 104,
    105, 106, 107, 108, 109, 110,
    10, 11, 12, 25, 31, 32, 33, 34, 43,
    68, 69, 70, 71, 72, 64, 65, 63, 66, 67, 73, 74, 75, 76, 77
  ];

  SB.PLANET_SKILLS = [
    {
      planet: 'Trái Đất (TĐ)',
      items: [
        { id: 0, name: 'Đấm Dragon', kind: 'atk' },
        { id: 1, name: 'Kamejoko', kind: 'atk' },
        { id: 6, name: 'Thái Dương Hạ San', kind: 'sup' },
        { id: 9, name: 'Kaioken', kind: 'atk' },
        { id: 10, name: 'Quả Cầu Kênh Khí', kind: 'atk' },
        { id: 19, name: 'Khiên Năng Lượng', kind: 'sup' },
        { id: 20, name: 'Dịch Chuyển Tức Thời', kind: 'sup' },
        { id: 22, name: 'Thôi Miên', kind: 'sup' },
        { id: 24, name: 'Super Kamejoko', kind: 'atk' }
      ]
    },
    {
      planet: 'Namek (NM)',
      items: [
        { id: 2, name: 'Đấm Demon', kind: 'atk' },
        { id: 17, name: 'Liên Hoàn', kind: 'atk' },
        { id: 3, name: 'Masenko', kind: 'atk' },
        { id: 7, name: 'Trị Thương', kind: 'sup' },
        { id: 11, name: 'Makankosappo', kind: 'atk' },
        { id: 12, name: 'Đẻ Trứng', kind: 'sup' },
        { id: 18, name: 'Biến Sôcôla', kind: 'atk' },
        { id: 19, name: 'Khiên Năng Lượng', kind: 'sup' },
        { id: 26, name: 'Ma Phong Ba', kind: 'atk' }
      ]
    },
    {
      planet: 'Xayda (XD)',
      items: [
        { id: 4, name: 'Đấm Galick', kind: 'atk' },
        { id: 5, name: 'Antomic', kind: 'atk' },
        { id: 8, name: 'Tái Tạo Năng Lượng', kind: 'sup' },
        { id: 13, name: 'Biến Hình Khỉ', kind: 'sup' },
        { id: 14, name: 'Tự Phát Nổ', kind: 'sup' },
        { id: 19, name: 'Khiên Năng Lượng', kind: 'sup' },
        { id: 21, name: 'Huýt Sáo', kind: 'sup' },
        { id: 23, name: 'Trói', kind: 'atk' },
        { id: 25, name: 'Ca Đích Liên Hoàn Chưởng', kind: 'atk' }
      ]
    }
  ];

  SB.mapName = function (id) {
    var n = parseInt(id, 10);
    if (isNaN(n) || n < 0) return 'Tự do';
    if (n >= 0 && n < NRO_MAP_NAMES.length) return NRO_MAP_NAMES[n];
    return 'Map ' + n;
  };

  SB.buildMapOptions = function (includeFree, selectedId) {
    var sel = parseInt(selectedId, 10);
    if (isNaN(sel)) sel = includeFree ? -1 : 82;
    var html = '';
    if (includeFree) {
      html += '<option value="-1"' + (sel === -1 ? ' selected' : '') + '>-1 · Đứng nguyên chỗ (không ép map)</option>';
    }
    html += '<optgroup label="★ Map Boss Nóng (Fide · Tương Lai · Cold · Namếc)">';
    for (var i = 0; i < HOT_BOSS_MAPS.length; i++) {
      var id = HOT_BOSS_MAPS[i];
      html += '<option value="' + id + '"' + (sel === id ? ' selected' : '') + '>' + SB.esc('M' + id + ' · ' + SB.mapName(id)) + '</option>';
    }
    html += '</optgroup>';
    html += '<optgroup label="Tất cả Map NRO">';
    for (var m = 0; m < NRO_MAP_NAMES.length; m++) {
      if (HOT_BOSS_MAPS.indexOf(m) !== -1) continue;
      html += '<option value="' + m + '"' + (sel === m ? ' selected' : '') + '>' + SB.esc('M' + m + ' · ' + NRO_MAP_NAMES[m]) + '</option>';
    }
    html += '</optgroup>';
    return html;
  };
})();
