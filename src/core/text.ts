/** A length of time in the largest unit that fits. */
export const span = (minutes: number) => (minutes < 60 ? `${minutes} 分钟` : `${minutes / 60} 小时`);
