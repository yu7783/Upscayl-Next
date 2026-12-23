import { NewsDocument } from "@common/front-matter";
import { atomWithStorage } from "jotai/utils";

export const showNewsModalAtom = atomWithStorage("showNewsModal", false);
export const newsAtom = atomWithStorage<NewsDocument>("news", null);
