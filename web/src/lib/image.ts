// Zmenšení fotky v prohlížeči před odesláním modelu (#347, #350): nejvýš 1600 px, JPEG. Překreslením
// do canvasu zmizí i EXIF s polohou; fotka se nikam neukládá.
export async function shrinkImage(file: File, max = 1600): Promise<string> {
  const img = await createImageBitmap(file);
  const k = Math.min(1, max / Math.max(img.width, img.height));
  const c = document.createElement('canvas');
  c.width = Math.round(img.width * k);
  c.height = Math.round(img.height * k);
  c.getContext('2d')!.drawImage(img, 0, 0, c.width, c.height);
  img.close();
  return c.toDataURL('image/jpeg', 0.85);
}
