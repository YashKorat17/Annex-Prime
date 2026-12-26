<script lang="ts">
 import { File as FileIcon, FileArchive, FileBox, FileImage, FileMusic, FileSpreadsheet, FileText, Film, Folder } from '@lucide/svelte';
 import { fileType, type StorageItem } from '$lib/storage';
 // The icon that says what a file of Storage is before its name is read: a folder, a document, a sheet, a photo, a CAD design…
 let {item,class:style='size-5'}:{item:StorageItem;class?:string}=$props();
 const byType:[RegExp,typeof FileIcon][]=[[/^(STL|OBJ|3DM|STEP|STP|IGES|IGS|BREP|BRP|PLY|3MF|AMF|GLB|GLTF|FBX|DAE|3DS|DXF|DWG|JCD|ZTL|MGX)$/,FileBox],[/^(XLSX?|CSV|ODS|TSV)$/,FileSpreadsheet],[/^(ZIP|RAR|7Z|GZ|TAR)$/,FileArchive],[/^(PDF|DOCX?|TXT|RTF|ODT|MD)$/,FileText]];
 let Icon=$derived.by(()=>{if(item.type==='folder')return Folder;const m=item.mime??'',t=fileType(item);
  if(m.startsWith('image/'))return FileImage;if(m.startsWith('video/'))return Film;if(m.startsWith('audio/'))return FileMusic;
  return byType.find(([of])=>of.test(t))?.[1]??(item.specs?FileBox:FileIcon)});
</script>

<Icon class={style} aria-hidden="true"/>
