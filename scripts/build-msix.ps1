$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
$MakeAppx = Join-Path $Root ".toolchain\msvc\Windows Kits\10\bin\10.0.26100.0\x64\makeappx.exe"
if (-not (Test-Path $MakeAppx)) {
    throw "makeappx.exe not found at $MakeAppx"
}

$OutDir = Join-Path $Root "dist\sparse"
$AssetsOut = Join-Path $OutDir "Assets"
New-Item -ItemType Directory -Force -Path $OutDir, $AssetsOut | Out-Null

$Stage = Join-Path $Root "target\msix_stage"
if (Test-Path $Stage) { Remove-Item $Stage -Recurse -Force }
New-Item -ItemType Directory -Force -Path (Join-Path $Stage "Assets") | Out-Null
Copy-Item "$Root\installer\sparse\AppxManifest.xml" "$Stage\AppxManifest.xml" -Force
Copy-Item "$Root\installer\Assets\*.png" "$Stage\Assets\" -Force

$MsixPath = Join-Path $OutDir "MultiRarShell.msix"
$CerPath = Join-Path $OutDir "MultiRarShell.cer"
$PfxPath = Join-Path $Root "target\dev_signing.pfx"
$PfxPass = ConvertTo-SecureString -String "MultiRarSparseDevSign" -Force -AsPlainText

if (Test-Path $MsixPath) { Remove-Item $MsixPath -Force }
& $MakeAppx pack /d $Stage /p $MsixPath /nv /o | Out-Null
if ($LASTEXITCODE -ne 0) { throw "makeappx pack failed with exit $LASTEXITCODE" }
Remove-Item $Stage -Recurse -Force

# Reuse cached PFX in target\ so rebuilds preserve the same Publisher certificate thumbprint
if (Test-Path $PfxPath) {
    $cert = Import-PfxCertificate -FilePath $PfxPath -CertStoreLocation "Cert:\CurrentUser\My" -Password $PfxPass -Exportable
} else {
    $cert = New-SelfSignedCertificate `
        -Type CodeSigningCert `
        -Subject "CN=Multi Rar Project, O=Multi Rar Project, C=ID" `
        -KeyAlgorithm RSA `
        -KeyLength 2048 `
        -HashAlgorithm SHA256 `
        -NotAfter (Get-Date).AddYears(5) `
        -CertStoreLocation "Cert:\CurrentUser\My"
    Export-PfxCertificate -Cert $cert -FilePath $PfxPath -Password $PfxPass | Out-Null
}

try {
    Export-Certificate -Cert $cert -FilePath $CerPath -Type CERT | Out-Null

    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;

public static class AppxSigner {
    [StructLayout(LayoutKind.Sequential)]
    struct SIGNER_FILE_INFO {
        public uint cbSize;
        [MarshalAs(UnmanagedType.LPWStr)] public string pwszFileName;
        public IntPtr hFile;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct SIGNER_SUBJECT_INFO {
        public uint cbSize;
        public IntPtr pdwIndex;
        public uint dwSubjectChoice;
        public IntPtr pSignerFileInfo;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct SIGNER_CERT_STORE_INFO {
        public uint cbSize;
        public IntPtr pSigningCert;
        public uint dwCertPolicy;
        public IntPtr hCertStore;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct SIGNER_CERT {
        public uint cbSize;
        public uint dwCertChoice;
        public IntPtr pCertStoreInfo;
        public IntPtr hwnd;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct SIGNER_SIGNATURE_INFO {
        public uint cbSize;
        public uint algidHash;
        public uint dwAttrChoice;
        public IntPtr pAttrAuthcode;
        public IntPtr psAuthenticated;
        public IntPtr psUnauthenticated;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct SIGNER_SIGN_EX2_PARAMS {
        public uint dwFlags;
        public IntPtr pSubjectInfo;
        public IntPtr pSigningCert;
        public IntPtr pSignatureInfo;
        public IntPtr pProviderInfo;
        public uint dwTimestampFlags;
        [MarshalAs(UnmanagedType.LPStr)] public string pszAlgorithmOid;
        [MarshalAs(UnmanagedType.LPWStr)] public string pwszTimestampURL;
        public IntPtr pCryptAttrs;
        public IntPtr pSipData;
        public IntPtr pSignerContext;
        public IntPtr pCryptoPolicy;
        public IntPtr pReserved;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct APPX_SIP_CLIENT_DATA {
        public IntPtr pSignerParams;
        public IntPtr pAppxSipState;
    }

    [DllImport("mssign32.dll", SetLastError = true)]
    static extern int SignerSignEx2(
        uint dwFlags,
        IntPtr pSubjectInfo,
        IntPtr pSigningCert,
        IntPtr pSignatureInfo,
        IntPtr pProviderInfo,
        uint dwTimestampFlags,
        [MarshalAs(UnmanagedType.LPStr)] string pszAlgorithmOid,
        [MarshalAs(UnmanagedType.LPWStr)] string pwszTimestampURL,
        IntPtr pCryptAttrs,
        IntPtr pSipData,
        out IntPtr ppSignerContext,
        IntPtr pCryptoPolicy,
        IntPtr pReserved
    );

    [DllImport("mssign32.dll", SetLastError = true)]
    static extern int SignerFreeSignerContext(IntPtr pSignerContext);

    public static void SignAppx(string msixPath, IntPtr pCertContext) {
        IntPtr pIdx = Marshal.AllocHGlobal(4);
        Marshal.WriteInt32(pIdx, 0);

        var fileInfo = new SIGNER_FILE_INFO {
            cbSize = (uint)Marshal.SizeOf(typeof(SIGNER_FILE_INFO)),
            pwszFileName = msixPath,
            hFile = IntPtr.Zero
        };
        IntPtr pFile = Marshal.AllocHGlobal(Marshal.SizeOf(fileInfo));
        Marshal.StructureToPtr(fileInfo, pFile, false);

        var subj = new SIGNER_SUBJECT_INFO {
            cbSize = (uint)Marshal.SizeOf(typeof(SIGNER_SUBJECT_INFO)),
            pdwIndex = pIdx,
            dwSubjectChoice = 1,
            pSignerFileInfo = pFile
        };
        IntPtr pSubj = Marshal.AllocHGlobal(Marshal.SizeOf(subj));
        Marshal.StructureToPtr(subj, pSubj, false);

        var store = new SIGNER_CERT_STORE_INFO {
            cbSize = (uint)Marshal.SizeOf(typeof(SIGNER_CERT_STORE_INFO)),
            pSigningCert = pCertContext,
            dwCertPolicy = 2,
            hCertStore = IntPtr.Zero
        };
        IntPtr pStore = Marshal.AllocHGlobal(Marshal.SizeOf(store));
        Marshal.StructureToPtr(store, pStore, false);

        var scert = new SIGNER_CERT {
            cbSize = (uint)Marshal.SizeOf(typeof(SIGNER_CERT)),
            dwCertChoice = 2,
            pCertStoreInfo = pStore,
            hwnd = IntPtr.Zero
        };
        IntPtr pCert = Marshal.AllocHGlobal(Marshal.SizeOf(scert));
        Marshal.StructureToPtr(scert, pCert, false);

        var sigInfo = new SIGNER_SIGNATURE_INFO {
            cbSize = (uint)Marshal.SizeOf(typeof(SIGNER_SIGNATURE_INFO)),
            algidHash = 0x0000800C,
            dwAttrChoice = 0,
            pAttrAuthcode = IntPtr.Zero,
            psAuthenticated = IntPtr.Zero,
            psUnauthenticated = IntPtr.Zero
        };
        IntPtr pSigInfo = Marshal.AllocHGlobal(Marshal.SizeOf(sigInfo));
        Marshal.StructureToPtr(sigInfo, pSigInfo, false);

        IntPtr pEx2 = Marshal.AllocHGlobal(Marshal.SizeOf(typeof(SIGNER_SIGN_EX2_PARAMS)));
        IntPtr pSipData = Marshal.AllocHGlobal(Marshal.SizeOf(typeof(APPX_SIP_CLIENT_DATA)));

        var ex2 = new SIGNER_SIGN_EX2_PARAMS {
            dwFlags = 0,
            pSubjectInfo = pSubj,
            pSigningCert = pCert,
            pSignatureInfo = pSigInfo,
            pProviderInfo = IntPtr.Zero,
            dwTimestampFlags = 0,
            pszAlgorithmOid = null,
            pwszTimestampURL = null,
            pCryptAttrs = IntPtr.Zero,
            pSipData = pSipData,
            pSignerContext = IntPtr.Zero,
            pCryptoPolicy = IntPtr.Zero,
            pReserved = IntPtr.Zero
        };
        Marshal.StructureToPtr(ex2, pEx2, false);

        var sipData = new APPX_SIP_CLIENT_DATA {
            pSignerParams = pEx2,
            pAppxSipState = IntPtr.Zero
        };
        Marshal.StructureToPtr(sipData, pSipData, false);

        IntPtr ctx = IntPtr.Zero;
        try {
            int hr = SignerSignEx2(0, pSubj, pCert, pSigInfo, IntPtr.Zero, 0, null, null, IntPtr.Zero, pSipData, out ctx, IntPtr.Zero, IntPtr.Zero);
            if (hr != 0) throw new Exception("SignerSignEx2 failed with HRESULT 0x" + hr.ToString("X8"));
            var sipOut = (APPX_SIP_CLIENT_DATA)Marshal.PtrToStructure(pSipData, typeof(APPX_SIP_CLIENT_DATA));
            if (sipOut.pAppxSipState != IntPtr.Zero) {
                Marshal.Release(sipOut.pAppxSipState);
            }
        } finally {
            if (ctx != IntPtr.Zero) SignerFreeSignerContext(ctx);
            Marshal.FreeHGlobal(pSipData);
            Marshal.FreeHGlobal(pEx2);
            Marshal.FreeHGlobal(pSigInfo);
            Marshal.FreeHGlobal(pCert);
            Marshal.FreeHGlobal(pStore);
            Marshal.FreeHGlobal(pSubj);
            Marshal.FreeHGlobal(pFile);
            Marshal.FreeHGlobal(pIdx);
        }
    }
}
"@

    [AppxSigner]::SignAppx($MsixPath, $cert.Handle)
} finally {
    Get-Item "Cert:\CurrentUser\My\$($cert.Thumbprint)" -ErrorAction SilentlyContinue | Remove-Item -ErrorAction SilentlyContinue
}

$sig = Get-AuthenticodeSignature -FilePath $MsixPath
if (-not $sig.SignerCertificate) {
    throw "MSIX signature verification failed: SignerCertificate is null (status: $($sig.Status))"
}
Write-Host "MSIX packed and signed: $MsixPath (Thumbprint: $($sig.SignerCertificate.Thumbprint), Status: $($sig.Status))"
