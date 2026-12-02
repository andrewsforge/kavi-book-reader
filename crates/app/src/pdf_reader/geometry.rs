//! Shared source-page coordinates for PDF raster, text and bounded zoom.

/// Install geometry helpers; PDF.js applies intrinsic rotation and userUnit once.
pub const GEOMETRY_JS: &str = r"
(function(){
  if (window.__kaviPdfGeometry) { return; }
  function viewportRect(page, rect) {
    var v = page.getViewport({ scale: 1 });
    var a = v.convertToViewportPoint(rect[0], rect[1]);
    var b = v.convertToViewportPoint(rect[2], rect[3]);
    return { x: Math.min(a[0], b[0]), y: Math.min(a[1], b[1]),
      width: Math.abs(b[0]-a[0]), height: Math.abs(b[1]-a[1]) };
  }
  function fit(page, rect, width, height) {
    var box = viewportRect(page, rect);
    var scale = Math.min(width / box.width, height / box.height);
    return { rect: rect, x: box.x, y: box.y, scale: scale,
      width: box.width * scale, height: box.height * scale };
  }
  function textLayer(page, g, element) {
    var v = page.getViewport({ scale: g.scale });
    // TextLayer spans use the unrotated rawDims box, not viewport canvas offsets.
    var totalScale = v.scale * v.userUnit;
    var w = v.rawDims.pageWidth * totalScale;
    var h = v.rawDims.pageHeight * totalScale;
    var rotation = ((v.rotation % 360) + 360) % 360;
    var matrix = rotation === 90 ? [0,1,-1,0,h,0] :
      rotation === 180 ? [-1,0,0,-1,w,h] :
      rotation === 270 ? [0,-1,1,0,0,w] : [1,0,0,1,0,0];
    matrix[4] -= g.x * g.scale;
    matrix[5] -= g.y * g.scale;
    element.style.width = w + 'px';
    element.style.height = h + 'px';
    element.style.transform = 'matrix(' + matrix.join(',') + ')';
    // setLayerDimensions expects this variable and must retain the full text box.
    element.style.setProperty('--total-scale-factor', String(totalScale));
    element.style.setProperty('--scale-factor', String(totalScale));
    return v;
  }
  window.__kaviPdfGeometry = { fit: fit, textLayer: textLayer };
})();
";
