/* Own native x86_64 check: same arithmetic sequence in asm. */
#include <stdio.h>
int main(void){
  long out; static unsigned char buf[64];
  __asm__ volatile(
    "movl $19, %%eax\n\t movq %1, %%rbx\n\t movl $23, %%ecx\n\t"
    "addl %%ecx, %%eax\n\t movl %%eax, 8(%%rbx)\n\t pushq %%rax\n\t popq %%rdx\n\t"
    "addl 8(%%rbx), %%edx\n\t movl $8, %%ecx\n\t movl (%%rbx,%%rcx), %%esi\n\t"
    "addl %%esi, %%edx\n\t movl %%edx, %k0\n\t"
    : "=r"(out) : "r"(buf) : "rax","rbx","rcx","rdx","rsi","memory");
  printf("native=%ld\n",out);
  return out==126?0:1;
}
