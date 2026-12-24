import { Fragment, createElement, type ReactNode } from 'react';
import { pieces } from './words';

/** A sentence with something else than text in it: a bold word, a button, a path. */
export const trx = (key: string, put: Record<string, ReactNode>) => createElement(Fragment, null, ...pieces(key).map((p, i) => (i % 2 ? put[p] : p)));
