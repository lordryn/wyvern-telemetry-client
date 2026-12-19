using System;
using System.Runtime.InteropServices;

// Keep the installed shortcut and running window grouped across versioned release paths.
internal static class TaskbarIdentity {
    internal const string Id = "Wyvern.Telemetry.Client";

    [DllImport("shell32.dll", CharSet=CharSet.Unicode, ExactSpelling=true)]
    static extern int SetCurrentProcessExplicitAppUserModelID(string id);

    internal static void RegisterProcess() {
        Marshal.ThrowExceptionForHR(SetCurrentProcessExplicitAppUserModelID(Id));
    }

    [StructLayout(LayoutKind.Sequential, Pack=4)]
    struct PropertyKey {
        internal Guid format;
        internal uint property;
    }

    // A VT_LPWSTR PROPVARIANT. Reserve the full native union on x86 and x64.
    [StructLayout(LayoutKind.Explicit, Size=24)]
    struct StringValue {
        [FieldOffset(0)] internal ushort type;
        [FieldOffset(8)] internal IntPtr text;
    }

    [ComImport, Guid("886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IPropertyStore {
        void GetCount(out uint count);
        void GetAt(uint index, out PropertyKey key);
        void GetValue(ref PropertyKey key, out StringValue value);
        void SetValue(ref PropertyKey key, ref StringValue value);
        void Commit();
    }

    [DllImport("shell32.dll", CharSet=CharSet.Unicode, ExactSpelling=true)]
    static extern int SHGetPropertyStoreFromParsingName(string path, IntPtr context, uint flags,
        ref Guid iid, [MarshalAs(UnmanagedType.Interface)] out IPropertyStore store);

    internal static void RegisterShortcut(string path) {
        var iid=typeof(IPropertyStore).GUID;
        var key=new PropertyKey { format=new Guid("9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3"), property=5 };
        IPropertyStore store;
        const uint readWrite=2;
        Marshal.ThrowExceptionForHR(SHGetPropertyStoreFromParsingName(path,IntPtr.Zero,readWrite,ref iid,out store));
        try {
            var value=new StringValue { type=(ushort)VarEnum.VT_LPWSTR, text=Marshal.StringToCoTaskMemUni(Id) };
            try {
                store.SetValue(ref key,ref value);
                store.Commit();
            } finally { Marshal.FreeCoTaskMem(value.text); }
        } finally { Marshal.ReleaseComObject(store); }
    }
}
