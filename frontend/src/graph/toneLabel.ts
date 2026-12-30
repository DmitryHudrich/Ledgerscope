import { nativeSymbol } from '../lib/chain';
import type { LinkTone } from './model';

export function toneLabel(tone: LinkTone): string {
  switch (tone) {
    case 'eth':
      return `${nativeSymbol()} transfers`;
    case 'token':
      return 'Token transfers';
    case 'mixed':
      return `${nativeSymbol()} + token transfers`;
    case 'swap':
      return 'Swaps';
    case 'approval':
      return 'Approvals to spend tokens';
    case 'wrap':
      return `${nativeSymbol()} wrapping and unwrapping`;
    case 'call':
      return 'Contract calls';
    case 'deployment':
      return 'Contract creation';
    case 'system':
      return 'Network operations';
  }
}
