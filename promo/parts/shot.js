// A piece of a screenshot, filling `el`: `crop` is [x, y, width, height] in the picture's own
// pixels. A crop of another shape than `el` is cut evenly at its longer sides.
const Shot = (el, { src, crop: [x, y, w, h] }) => {
  const img = new Image();
  img.onload = () => {
    const k = Math.max(el.clientWidth / w, el.clientHeight / h);
    Object.assign(img.style, {
      width: img.naturalWidth * k + 'px',
      left: (el.clientWidth - w * k) / 2 - x * k + 'px',
      top: (el.clientHeight - h * k) / 2 - y * k + 'px',
    });
  };
  img.src = src;
  el.classList.add('shot'); el.append(img);
};
