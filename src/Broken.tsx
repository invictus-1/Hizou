// What's there when the page itself broke, instead of nothing at all.
import React from 'react';
import { pageGone } from './trouble';
import { Button } from './ui';
import { tr } from './words';

export class Whole extends React.Component<{ children: React.ReactNode }, { broken: boolean }> {
  state = { broken: false };
  static getDerivedStateFromError() { return { broken: true }; }
  componentDidCatch(error: unknown) { pageGone(error); }
  render() {
    if (!this.state.broken) return this.props.children;
    return <div className="hz-broken" role="alert"><h1>{tr('Something went wrong')}</h1><p>{tr("Hizou's window stopped working. Your files are fine.")}</p><Button variant="primary" onClick={() => location.reload()}>{tr('Load it again')}</Button></div>;
  }
}
