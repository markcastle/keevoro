// What kind of file a tile stands for, said in a few words when there is
// no picture to show: "PSD file", "MOV video". A person then sees why the
// tile is empty (Keevoro cannot draw that kind) without having to hover.

/** The ending of a file's name, in capitals, when it has a sensible one. */
export function ending(name: string): string | null {
  const dot = name.lastIndexOf('.')
  if (dot <= 0 || dot === name.length - 1) return null
  const end = name.slice(dot + 1)
  return /^[a-z0-9]{1,8}$/i.test(end) ? end.toUpperCase() : null
}

/** "PSD file" or "MOV video"; with no ending to go by, "Video" or nothing. */
export function kindWords(name: string, isVideo: boolean): string | null {
  const end = ending(name)
  if (!end) return isVideo ? 'Video' : null
  return `${end} ${isVideo ? 'video' : 'file'}`
}
