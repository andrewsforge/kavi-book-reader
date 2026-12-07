async function (specs) {
  // The aliases come only from the native catalogue. Author styles are not admitted.
  const fonts = document.fonts;
  if (!fonts || !Array.isArray(specs) || !specs.length) return null;
  const family = value => String(value).trim().replace(/^['"]|['"]$/g, '');
  const weight = value => value === 'normal' ? '400' : value === 'bold' ? '700' : String(value);
  const stretch = value => ({'ultra-condensed':'50%', 'extra-condensed':'62.5%',
    'condensed':'75%', 'semi-condensed':'87.5%', 'normal':'100%', 'semi-expanded':'112.5%',
    'expanded':'125%', 'extra-expanded':'150%', 'ultra-expanded':'200%'})[value] || value;
  const identity = (name, value) => [name, weight(value.weight), value.style, stretch(value.stretch)].join('|');
  const fullRange = face => face.unicodeRange.toUpperCase() === 'U+0-10FFFF' &&
    face.featureSettings === 'normal' && (!face.variationSettings || face.variationSettings === 'normal');
  const names = new Set(specs.map(spec => spec.family));
  const current = new Map();
  for (const face of fonts) {
    const name = family(face.family);
    if (!names.has(name)) continue;
    const key = identity(name, face);
    if (current.has(key) || !fullRange(face)) return null;
    current.set(key, face);
  }
  if (current.size !== specs.length) return null;
  const indexes = new Map();
  for (const [index, spec] of specs.entries()) {
    const key = identity(spec.family, spec);
    if (!current.has(key) || indexes.has(key)) return null;
    indexes.set(key, index);
  }
  let timer;
  try {
    const loaded = await Promise.race([
      Promise.all(Array.from(current.values(), face => face.load())).then(() => true),
      new Promise(resolve => { timer = setTimeout(() => resolve(false), 2000); }),
    ]);
    if (!loaded || !bound()) return null;
  } catch (_) {
    return null;
  } finally {
    clearTimeout(timer);
  }
  function bound() {
    let count = 0;
    for (const face of document.fonts) {
      const name = family(face.family);
      if (!names.has(name)) continue;
      if (current.get(identity(name, face)) !== face || face.status !== 'loaded' || !fullRange(face)) return false;
      count++;
    }
    return count === current.size;
  }
  function selected(unit) {
    const style = getComputedStyle(unit);
    if (style.direction !== 'ltr' || style.writingMode !== 'horizontal-tb' ||
        style.unicodeBidi !== 'normal' || style.textTransform !== 'none' ||
        style.fontVariantCaps !== 'normal' || style.fontVariantLigatures !== 'normal' ||
        style.fontVariantNumeric !== 'normal' || style.fontVariantEastAsian !== 'normal' ||
        style.fontFeatureSettings !== 'normal' || style.fontVariationSettings !== 'normal' ||
        (style.fontSizeAdjust && style.fontSizeAdjust !== 'none')) return null;
    const name = family(style.fontFamily.split(',', 1)[0]);
    const key = identity(name, {weight:style.fontWeight, style:style.fontStyle, stretch:style.fontStretch});
    return indexes.get(key) ?? null;
  }
  function classify(rows) {
    if (!bound()) return null;
    const groups = new Map();
    return rows.map(({unit, key}) => {
      if (unit.childNodes.length !== 1 || unit.firstChild.nodeType !== Node.TEXT_NODE) return null;
      // Plain siblings share a style in the fixed reader sheets, without author selectors.
      if (!groups.has(key)) groups.set(key, selected(unit));
      return groups.get(key);
    });
  }
  return {bound, classify};
}
