#include <stdio.h>
#include <stdlib.h>
#include <string.h>
typedef unsigned long ULONG;
ULONG HvpHeaderCheckSum(void *BaseBlock);
int main(int argc,char**argv){
 FILE*f=fopen(argv[1],"rb"); if(!f){perror("open");return 2;}
 unsigned char buf[4096]; size_t n=fread(buf,1,sizeof buf,f); fclose(f);
 printf("read=%zu sig=%.4s seq1=%lu seq2=%lu major=%lu minor=%lu rootcell=0x%lx length=%lu\n",n,buf,
  *(ULONG*)(buf+4),*(ULONG*)(buf+8),*(ULONG*)(buf+20),*(ULONG*)(buf+24),*(ULONG*)(buf+36),*(ULONG*)(buf+40));
 ULONG stored=*(ULONG*)(buf+127*4);
 ULONG calc=HvpHeaderCheckSum(buf);
 printf("stored_checksum=0x%08lx wrk_calc=0x%08lx %s\n",stored,calc,stored==calc?"MATCH":"MISMATCH");
 return stored==calc?0:1;
}
