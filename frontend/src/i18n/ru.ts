import { part1 } from './ru/part1';
import { part2 } from './ru/part2';
import { part3 } from './ru/part3';
import { part4 } from './ru/part4';
import { extra } from './ru/extra';

export const RU: Record<string, string> = { ...part1, ...part2, ...part3, ...part4, ...extra };
