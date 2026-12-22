// SPDX-License-Identifier: 0BSD
// Start the fixed sibling renderer with only its dedicated IPC handles.
#define WIN32_LEAN_AND_MEAN
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <userenv.h>
#include <objbase.h>
#include <sddl.h>
#include <shlobj.h>
#include <aclapi.h>
#pragma comment(lib,"shell32.lib")
#include <filesystem>
#include <fstream>
#pragma comment(lib,"ole32.lib")
#include <cstdio>
#include <string>
#include <vector>
#pragma comment(lib,"userenv.lib")
#pragma comment(lib,"advapi32.lib")

[[noreturn]] void stop(const char *what) {
  fprintf(stderr,"%s: %lu\n",what,GetLastError()); throw 61;
}
constexpr const wchar_t* files[]={L"draw.exe",L"wasmtime.dll",L"openworms_graphics_admission.dll"};
struct Sandbox {
  std::wstring name, dir;
  PSID sid=nullptr;
  HANDLE job=nullptr, child=nullptr;
  ~Sandbox() {cleanup();}
  bool cleanup() {
    // All faults close the Job before removing its executable files.
    bool ok=true;
    if(job){CloseHandle(job);job=nullptr;}
    if(child){ok=WaitForSingleObject(child,4000)==WAIT_OBJECT_0;CloseHandle(child);child=nullptr;}
    if(!dir.empty()){
      for(auto file:files) {
        const auto path=dir+L"\\"+file;
        if(!DeleteFileW(path.c_str())&&GetLastError()!=ERROR_FILE_NOT_FOUND)ok=false;
      }
      if(!RemoveDirectoryW(dir.c_str()))ok=false;
      dir.clear();
    }
    if(sid){FreeSid(sid);sid=nullptr;if(FAILED(DeleteAppContainerProfile(name.c_str())))ok=false;}
    return ok;
  }
  std::wstring sidText(PSID value) {
    LPWSTR text=nullptr;
    if(!ConvertSidToStringSidW(value,&text))stop("format SID");
    std::wstring result(text);LocalFree(text);return result;
  }
  void stage(const std::wstring& source) {
    GUID id{};
    if(CoCreateGuid(&id)!=S_OK)stop("create graphics identity");
    wchar_t suffix[33]{};
    swprintf_s(suffix,L"%08lx%04x%04x%02x%02x%02x%02x%02x%02x%02x%02x",id.Data1,
      id.Data2,id.Data3,id.Data4[0],id.Data4[1],id.Data4[2],id.Data4[3],
      id.Data4[4],id.Data4[5],id.Data4[6],id.Data4[7]);
    name=L"OpenWorms.Graphics.Isolated."+std::wstring(suffix);
    PSID created=nullptr;
    HRESULT result=CreateAppContainerProfile(name.c_str(),L"OpenWorms graphics",L"Session renderer",nullptr,0,&created);
    if(FAILED(result)){if(created)FreeSid(created);SetLastError(result);stop("create graphics profile");}
    sid=created;
    HANDLE token=nullptr;
    if(!OpenProcessToken(GetCurrentProcess(),TOKEN_QUERY,&token))stop("open current token");
    DWORD size=0;GetTokenInformation(token,TokenUser,nullptr,0,&size);
    std::vector<unsigned char> data(size);
    BOOL got=GetTokenInformation(token,TokenUser,data.data(),size,&size);CloseHandle(token);
    if(!got)stop("current user SID");
    auto user=reinterpret_cast<TOKEN_USER*>(data.data())->User.Sid;
    const auto acl=L"D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;"+sidText(user)
      +L")(A;OICI;GRGX;;;"+sidText(sid)+L")";
    PSECURITY_DESCRIPTOR descriptor=nullptr;
    if(!ConvertStringSecurityDescriptorToSecurityDescriptorW(acl.c_str(),SDDL_REVISION_1,&descriptor,nullptr))
      stop("build graphics directory permissions");
    PWSTR local=nullptr;
    HRESULT location=SHGetKnownFolderPath(FOLDERID_LocalAppData,0,nullptr,&local);
    if(FAILED(location)){LocalFree(descriptor);SetLastError(location);stop("local application data");}
    std::wstring root(local);CoTaskMemFree(local);
    PSID owner=nullptr;PSECURITY_DESCRIPTOR ownerDescriptor=nullptr;
    const auto flags=GetFileAttributesW(root.c_str());
    const DWORD ownership=GetNamedSecurityInfoW(root.data(),SE_FILE_OBJECT,OWNER_SECURITY_INFORMATION,
      &owner,nullptr,nullptr,nullptr,&ownerDescriptor);
    const bool owned=ownership==ERROR_SUCCESS && EqualSid(owner,user);
    LocalFree(ownerDescriptor);
    if(!owned||flags==INVALID_FILE_ATTRIBUTES||!(flags&FILE_ATTRIBUTE_DIRECTORY)
        ||(flags&FILE_ATTRIBUTE_REPARSE_POINT)){
      LocalFree(descriptor);stop("graphics storage is not a private local directory");
    }
    const auto leaf=root+L"\\"+name;
    SECURITY_ATTRIBUTES security={sizeof(security),descriptor,FALSE};
    BOOL made=CreateDirectoryW(leaf.c_str(),&security);LocalFree(descriptor);
    if(!made)stop("create private graphics directory");
    dir=leaf;
    auto attributes=GetFileAttributesW(source.c_str());
    if(attributes==INVALID_FILE_ATTRIBUTES || !(attributes&FILE_ATTRIBUTE_DIRECTORY)
        || (attributes&FILE_ATTRIBUTE_REPARSE_POINT))stop("invalid installed graphics runtime");
    for(auto file:files){
      const auto from=source+L"\\"+file, to=dir+L"\\"+file;
      attributes=GetFileAttributesW(from.c_str());
      if(attributes==INVALID_FILE_ATTRIBUTES || (attributes&(FILE_ATTRIBUTE_REPARSE_POINT|FILE_ATTRIBUTE_DIRECTORY)))
        stop("missing installed graphics component");
      // Create new files inside the private directory so they inherit its exact ACL,
      // never the rights on the original installation.
      std::ifstream input(std::filesystem::path(from),std::ios::binary|std::ios::ate);
      const auto length=input.tellg();
      if(length<=0||length>32*(1<<20))stop("graphics component size");
      input.seekg(0);
      std::ofstream output(std::filesystem::path(to),std::ios::binary);
      output<<input.rdbuf();output.close();
      if(!input||!output)stop("copy installed graphics component");
    }
  }
};
int launch(int argc,wchar_t**argv) {
  if(argc!=2) return 2;
  Sandbox sandbox;
  wchar_t app[32768];
  const DWORD length=GetModuleFileNameW(nullptr,app,32768);
  if(!length || length>=32768)stop("app path");
  std::wstring exe(app,length);
  const auto split=exe.find_last_of(L'\\');
  if(split==std::wstring::npos)stop("app directory");
  const auto sourceDir=exe.substr(0,split+1)+L"bin";
  wchar_t *tail=nullptr;DWORD parent=wcstoul(argv[1],&tail,10);
  if(!parent || !tail || *tail)return 2;
  HANDLE owner=OpenProcess(SYNCHRONIZE,FALSE,parent);
  if(!owner || WaitForSingleObject(owner,0)!=WAIT_TIMEOUT)stop("viewer lifetime");
  HANDLE allowed[2]{};
  for(int n=0;n<2;n++){
    HANDLE source=GetStdHandle(n?STD_OUTPUT_HANDLE:STD_INPUT_HANDLE);
    if(GetFileType(source)!=FILE_TYPE_PIPE || !DuplicateHandle(GetCurrentProcess(),source,GetCurrentProcess(),&allowed[n],0,TRUE,DUPLICATE_SAME_ACCESS))
      stop("dedicated IPC pipe required");
  }
  const auto eventName=L"Local\\OpenWorms.Graphics.Cancel."+std::to_wstring(GetCurrentProcessId());
  HANDLE cancel=CreateEventW(nullptr,TRUE,FALSE,eventName.c_str());
  if(!cancel||GetLastError()==ERROR_ALREADY_EXISTS)stop("graphics cancellation event");
  sandbox.stage(sourceDir);
  if(WaitForSingleObject(cancel,0)==WAIT_OBJECT_0||WaitForSingleObject(owner,0)!=WAIT_TIMEOUT)return sandbox.cleanup()?0:61;
  const auto& dir=sandbox.dir;
  const auto path=dir+L"\\draw.exe";
  PSID sid=sandbox.sid;
  HANDLE job=CreateJobObjectW(nullptr,nullptr);if(!job)stop("create job");sandbox.job=job;
  JOBOBJECT_EXTENDED_LIMIT_INFORMATION lim{};
  lim.BasicLimitInformation.LimitFlags=JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE|JOB_OBJECT_LIMIT_ACTIVE_PROCESS|JOB_OBJECT_LIMIT_PROCESS_MEMORY;
  lim.BasicLimitInformation.ActiveProcessLimit=1;
  lim.ProcessMemoryLimit=512u<<20;
  if(!SetInformationJobObject(job,JobObjectExtendedLimitInformation,&lim,sizeof(lim)))stop("job limits");
  SECURITY_CAPABILITIES caps{};caps.AppContainerSid=sid;
  SIZE_T bytes=0;InitializeProcThreadAttributeList(nullptr,3,0,&bytes);
  std::vector<unsigned char> storage(bytes);
  auto attrs=reinterpret_cast<PPROC_THREAD_ATTRIBUTE_LIST>(storage.data());
  if(!InitializeProcThreadAttributeList(attrs,3,0,&bytes)||
    !UpdateProcThreadAttribute(attrs,0,PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,&caps,sizeof(caps),nullptr,nullptr)||
    !UpdateProcThreadAttribute(attrs,0,PROC_THREAD_ATTRIBUTE_HANDLE_LIST,allowed,sizeof(allowed),nullptr,nullptr)||
    !UpdateProcThreadAttribute(attrs,0,PROC_THREAD_ATTRIBUTE_JOB_LIST,&job,sizeof(job),nullptr,nullptr))stop("required launch attributes");
  STARTUPINFOEXW si{};si.StartupInfo.cb=sizeof(si);si.StartupInfo.dwFlags=STARTF_USESTDHANDLES;
  si.StartupInfo.hStdInput=allowed[0];si.StartupInfo.hStdOutput=si.StartupInfo.hStdError=allowed[1];si.lpAttributeList=attrs;
  PROCESS_INFORMATION proc{};std::wstring env;
  // Windows needs the standard profile paths to construct an AppContainer environment.
  // Never send the parent environment wholesale: it can contain service credentials.
  for(const wchar_t* name: {L"APPDATA",L"COMPUTERNAME",L"HOMEDRIVE",L"HOMEPATH",L"LOCALAPPDATA",L"ProgramData",L"ProgramFiles",L"PUBLIC",L"SystemDrive",L"SystemRoot",L"TEMP",L"TMP",L"USERDOMAIN",L"USERNAME",L"USERPROFILE",L"windir"}){
    wchar_t value[32768]{};auto len=GetEnvironmentVariableW(name,value,32768);
    if(len && len<32768){env+=name;env+=L"=";env+=value;env.push_back(0);}
  }
  env.push_back(0);
  std::wstring cmd=L"\""+path+L"\"";
  if(!CreateProcessW(path.c_str(),cmd.data(),nullptr,nullptr,TRUE,
      EXTENDED_STARTUPINFO_PRESENT|CREATE_SUSPENDED|CREATE_NO_WINDOW|CREATE_UNICODE_ENVIRONMENT,
      env.data(),dir.c_str(),&si.StartupInfo,&proc))stop("restricted helper unavailable");
  sandbox.child=proc.hProcess;
  HANDLE token=nullptr;DWORD appContainer=0,got=0;BOOL member=FALSE;
  if(!OpenProcessToken(proc.hProcess,TOKEN_QUERY,&token)||
     !GetTokenInformation(token,TokenIsAppContainer,&appContainer,sizeof(appContainer),&got)||!appContainer||
     !IsProcessInJob(proc.hProcess,job,&member)||!member)stop("unexpected child security state");
  GetTokenInformation(token,TokenAppContainerSid,nullptr,0,&got);std::vector<unsigned char> sidBuffer(got);
  if(!got||!GetTokenInformation(token,TokenAppContainerSid,sidBuffer.data(),got,&got)||
    !EqualSid(reinterpret_cast<TOKEN_APPCONTAINER_INFORMATION*>(sidBuffer.data())->TokenAppContainer,sid))stop("unexpected package SID");
  GetTokenInformation(token,TokenCapabilities,nullptr,0,&got);std::vector<unsigned char> groups(got);
  if(!got||!GetTokenInformation(token,TokenCapabilities,groups.data(),got,&got)||
    reinterpret_cast<TOKEN_GROUPS*>(groups.data())->GroupCount)stop("unexpected capability");
  CloseHandle(token);DeleteProcThreadAttributeList(attrs);
  if(ResumeThread(proc.hThread)==(DWORD)-1)stop("resume");
  CloseHandle(proc.hThread);CloseHandle(allowed[0]);CloseHandle(allowed[1]);
  HANDLE watch[3]={proc.hProcess,owner,cancel};
  DWORD signal=WaitForMultipleObjects(3,watch,FALSE,INFINITE);
  DWORD code=0;
  if(signal==WAIT_FAILED)code=61;
  else if(signal==WAIT_OBJECT_0&&!GetExitCodeProcess(proc.hProcess,&code))code=61;
  return sandbox.cleanup()?code:61;
}
int wmain(int argc,wchar_t**argv) {
  try {return launch(argc,argv);}
  catch(int error){return error;}
  catch(...){return 61;}
}
