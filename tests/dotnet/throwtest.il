.assembly extern System.Runtime { .ver 8:0:0:0 .publickeytoken = (B0 3F 5F 7F 11 D5 0A 3A) }
.assembly extern System.Console { .ver 8:0:0:0 .publickeytoken = (B0 3F 5F 7F 11 D5 0A 3A) }
.assembly throwtest { .ver 1:0:0:0 }
.module throwtest.dll
.class public auto ansi Program extends [System.Runtime]System.Object
{
  .method public static int32 Fib(int32 n) cil managed
  {
    .maxstack 8
    ldarg.0
    ldc.i4.2
    blt.s base
    ldarg.0
    ldc.i4.1
    sub
    call int32 Program::Fib(int32)
    ldarg.0
    ldc.i4.2
    sub
    call int32 Program::Fib(int32)
    add
    ret
  base:
    ldarg.0
    ret
  }
  .method public static void Main(string[] args) cil managed
  {
    .entrypoint
    .maxstack 8
    .locals init (int32 V_0, int32 V_1, class [System.Runtime]System.Exception V_2, string V_3)
    // recursion
    ldc.i4.s 10
    call int32 Program::Fib(int32)
    stloc.0
    ldstr "fib10="
    ldloca.s V_0
    call instance string [System.Runtime]System.Int32::ToString()
    call string [System.Runtime]System.String::Concat(string, string)
    call void [System.Console]System.Console::WriteLine(string)
    // loop
    ldc.i4.1
    stloc.0
    ldc.i4.0
    stloc.1
  loop:
    ldloc.1
    ldloc.0
    ldloc.0
    mul
    add
    stloc.1
    ldloc.0
    ldc.i4.1
    add
    stloc.0
    ldloc.0
    ldc.i4.s 10
    ble.s loop
    ldloc.1
    stloc.0
    ldstr "sum="
    ldloca.s V_0
    call instance string [System.Runtime]System.Int32::ToString()
    call string [System.Runtime]System.String::Concat(string, string)
    call void [System.Console]System.Console::WriteLine(string)
    // nested try/finally + throw + catch message
    .try
    {
      .try
      {
        ldstr "boom"
        newobj instance void [System.Runtime]System.Exception::.ctor(string)
        throw
        leave.s done1
      }
      finally
      {
        ldstr "finally"
        call void [System.Console]System.Console::WriteLine(string)
        endfinally
      }
    }
    catch [System.Runtime]System.Exception
    {
      stloc.2
      ldstr "catch="
      ldloc.2
      callvirt instance string [System.Runtime]System.Exception::get_Message()
      call string [System.Runtime]System.String::Concat(string, string)
      call void [System.Console]System.Console::WriteLine(string)
      leave.s done1
    }
  done1:
    // rethrow to outer catch
    .try
    {
      .try
      {
        ldstr "one"
        newobj instance void [System.Runtime]System.Exception::.ctor(string)
        throw
        leave.s done2
      }
      catch [System.Runtime]System.Exception
      {
        pop
        ldstr "innercatch"
        call void [System.Console]System.Console::WriteLine(string)
        rethrow
      }
    }
    catch [System.Runtime]System.Exception
    {
      stloc.2
      ldstr "outercatch="
      ldloc.2
      callvirt instance string [System.Runtime]System.Exception::get_Message()
      call string [System.Runtime]System.String::Concat(string, string)
      call void [System.Console]System.Console::WriteLine(string)
      leave.s done2
    }
  done2:
    // new throw inside catch caught by outer catch
    .try
    {
      .try
      {
        ldstr "one"
        newobj instance void [System.Runtime]System.Exception::.ctor(string)
        throw
        leave.s done3
      }
      catch [System.Runtime]System.Exception
      {
        pop
        ldstr "innercatch2"
        call void [System.Console]System.Console::WriteLine(string)
        ldstr "two"
        newobj instance void [System.Runtime]System.Exception::.ctor(string)
        throw
        leave.s done3
      }
    }
    catch [System.Runtime]System.Exception
    {
      stloc.2
      ldstr "outercatch2="
      ldloc.2
      callvirt instance string [System.Runtime]System.Exception::get_Message()
      call string [System.Runtime]System.String::Concat(string, string)
      call void [System.Console]System.Console::WriteLine(string)
      leave.s done3
    }
  done3:
    // filter clause
    .try
    {
      ldstr "f"
      newobj instance void [System.Runtime]System.Exception::.ctor(string)
      throw
      leave.s done4
    }
    filter
    {
      pop
      ldstr "filter"
      call void [System.Console]System.Console::WriteLine(string)
      ldc.i4.1
      endfilter
    }
    {
      pop
      ldstr "filtercatch"
      call void [System.Console]System.Console::WriteLine(string)
      leave.s done4
    }
  done4:
    // argc
    ldarg.0
    ldlen
    conv.i4
    stloc.0
    ldstr "argc="
    ldloca.s V_0
    call instance string [System.Runtime]System.Int32::ToString()
    call string [System.Runtime]System.String::Concat(string, string)
    call void [System.Console]System.Console::WriteLine(string)
    ldstr "after"
    call void [System.Console]System.Console::WriteLine(string)
    ret
  }
}
