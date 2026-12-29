// Host-only safety wrapper: refuse all Linux socket I/O before exec; fail if not enforced.
#include <linux/filter.h>
#include <linux/seccomp.h>
#include <linux/audit.h>
#include <sys/prctl.h>
#include <sys/syscall.h>
#include <stddef.h>
#include <errno.h>
#include <stdio.h>
#include <unistd.h>
#define DENY(syscall_nr) BPF_JUMP(BPF_JMP|BPF_JEQ|BPF_K,(syscall_nr),0,1), BPF_STMT(BPF_RET|BPF_K,SECCOMP_RET_ERRNO|EPERM)
int main(int argc,char **argv) {
 if(argc != 2) return 2;
 struct sock_filter code[]={
   BPF_STMT(BPF_LD|BPF_W|BPF_ABS,offsetof(struct seccomp_data,arch)),
   BPF_JUMP(BPF_JMP|BPF_JEQ|BPF_K,AUDIT_ARCH_X86_64,1,0),
   BPF_STMT(BPF_RET|BPF_K,SECCOMP_RET_KILL_PROCESS),
   BPF_STMT(BPF_LD|BPF_W|BPF_ABS,offsetof(struct seccomp_data,nr)),
   // Refuse the x32 syscall ABI namespace too.
   BPF_JUMP(BPF_JMP|BPF_JGE|BPF_K,0x40000000U,0,1),
   BPF_STMT(BPF_RET|BPF_K,SECCOMP_RET_KILL_PROCESS),
   DENY(SYS_socket), DENY(SYS_socketpair), DENY(SYS_connect), DENY(SYS_bind),
   DENY(SYS_listen), DENY(SYS_accept), DENY(SYS_accept4),
   DENY(SYS_sendto), DENY(SYS_sendmsg), DENY(SYS_sendmmsg),
   DENY(SYS_io_uring_setup),
   BPF_STMT(BPF_RET|BPF_K,SECCOMP_RET_ALLOW),
 };
 struct sock_fprog prog={.len=sizeof(code)/sizeof(code[0]),.filter=code};
 if(prctl(PR_SET_NO_NEW_PRIVS,1,0,0,0)||prctl(PR_SET_SECCOMP,SECCOMP_MODE_FILTER,&prog)) {perror("network denial unavailable");return 3;}
 errno=0;
 if(syscall(SYS_socket,2,1,0)!=-1||errno!=EPERM){fprintf(stderr,"socket denial check failed\n");return 4;}
 if (syscall(SYS_close_range,3U,~0U,0U) != 0) {
     perror("cannot close inherited descriptors");
     return 4;
 }

 fprintf(stderr,"socket creation/connect/bind/send forbidden by inherited seccomp; synthetic fixture only\n");
 execl(argv[1],argv[1],(char*)0);
 perror("exec");return 5;
}
