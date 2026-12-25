// The products ticked on the Products page, or the designs ticked in the CAD Designer, for a brochure: the PDF Maker takes them when it
// opens and empties this again. Kept in the page's memory, since a few hundred of them do not fit in an address.
export const brochurePicks: { ids: string[]; designs: string[] } = { ids: [], designs: [] };
/** What the brochure says of one item in place of its own record's words; the record itself never changes. facts goes by a detail's
 * label (blank hides it), more adds lines of the brochure's own, photos are the image IDs that show, the main one first. */
export interface BrochureEdit { title?: string; notes?: string; facts?: Record<string, string>; more?: [string, string][]; photos?: string[] }
